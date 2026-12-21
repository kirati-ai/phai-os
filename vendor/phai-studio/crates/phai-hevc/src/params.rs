//! The parameter sets (H.265 7.3.2.2, 7.3.2.3, 7.3.3, 7.3.4, 7.3.7, E.2.1) and what follows from
//! them (7.4.3.2, 7.4.3.3, 6.5.1): picture size in CTBs, the tiles, the scaling factors.
//!
//! What if: every count and size is checked against the spec's ranges before it sizes anything,
//! so a lying parameter set is refused, never a huge allocation; a set that uses what this
//! decoder does not do (the screen content, multilayer and 3D extensions, palette mode) is
//! refused with that said.

use crate::bits::BitReader;
use crate::Error;

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

/// The largest picture: level 6.2's MaxLumaPs (Table A.8), 35,651,584 luma samples.
pub const MAX_LUMA_PS: u64 = 35_651_584;

/// One short-term reference picture set (7.4.8): the POC differences before and after, and
/// whether each is used by the current picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StRps {
    pub neg: Vec<(i32, bool)>,
    pub pos: Vec<(i32, bool)>,
}

impl StRps {
    pub fn num_delta_pocs(&self) -> usize {
        self.neg.len() + self.pos.len()
    }
}

/// st_ref_pic_set( stRpsIdx ) (7.3.7, 7.4.8); `sets` are the SPS's sets read so far.
pub fn st_ref_pic_set(r: &mut BitReader, idx: usize, num_in_sps: usize, sets: &[StRps]) -> Result<StRps, Error> {
    let inter = idx != 0 && r.flag();
    if inter {
        let delta_idx = if idx == num_in_sps { r.ue()? as usize + 1 } else { 1 };
        if delta_idx > idx {
            return Err(bad("hevc: a reference picture set predicted from one not there"));
        }
        let ref_idx = idx - delta_idx;
        let rf = sets.get(ref_idx).ok_or(bad("hevc: a reference picture set predicted from one not there"))?;
        let sign = r.flag();
        let abs = r.ue()?;
        if abs > 32767 {
            return Err(bad("hevc: abs_delta_rps_minus1 out of range"));
        }
        let delta_rps = (1 - 2 * sign as i32) * (abs as i32 + 1);
        let n = rf.num_delta_pocs();
        let mut used = vec![false; n + 1];
        let mut use_delta = vec![true; n + 1];
        for j in 0..=n {
            used[j] = r.flag();
            if !used[j] {
                use_delta[j] = r.flag();
            }
        }
        // (7-61) and (7-62)
        let (rneg, rpos) = (&rf.neg, &rf.pos);
        let mut neg = Vec::new();
        for j in (0..rpos.len()).rev() {
            let d = rpos[j].0 + delta_rps;
            if d < 0 && use_delta[rneg.len() + j] {
                neg.push((d, used[rneg.len() + j]));
            }
        }
        if delta_rps < 0 && use_delta[n] {
            neg.push((delta_rps, used[n]));
        }
        for j in 0..rneg.len() {
            let d = rneg[j].0 + delta_rps;
            if d < 0 && use_delta[j] {
                neg.push((d, used[j]));
            }
        }
        let mut pos = Vec::new();
        for j in (0..rneg.len()).rev() {
            let d = rneg[j].0 + delta_rps;
            if d > 0 && use_delta[j] {
                pos.push((d, used[j]));
            }
        }
        if delta_rps > 0 && use_delta[n] {
            pos.push((delta_rps, used[n]));
        }
        for j in 0..rpos.len() {
            let d = rpos[j].0 + delta_rps;
            if d > 0 && use_delta[rneg.len() + j] {
                pos.push((d, used[rneg.len() + j]));
            }
        }
        if neg.len() > 16 || pos.len() > 16 {
            return Err(bad("hevc: a reference picture set too large"));
        }
        Ok(StRps { neg, pos })
    } else {
        let nn = r.ue()? as usize;
        let np = r.ue()? as usize;
        if nn > 16 || np > 16 || nn + np > 16 {
            return Err(bad("hevc: a reference picture set too large"));
        }
        let mut neg = Vec::with_capacity(nn);
        let mut poc = 0i32;
        for _ in 0..nn {
            let d = r.ue()?;
            if d > 32767 {
                return Err(bad("hevc: delta_poc_s0_minus1 out of range"));
            }
            poc -= d as i32 + 1;
            neg.push((poc, r.flag()));
        }
        let mut pos = Vec::with_capacity(np);
        poc = 0;
        for _ in 0..np {
            let d = r.ue()?;
            if d > 32767 {
                return Err(bad("hevc: delta_poc_s1_minus1 out of range"));
            }
            poc += d as i32 + 1;
            pos.push((poc, r.flag()));
        }
        Ok(StRps { neg, pos })
    }
}

/// profile_tier_level( 1, maxNumSubLayersMinus1 ) (7.3.3): the general profile kept, the rest
/// read past.
fn profile_tier_level(r: &mut BitReader, max_sub_layers_minus1: u32) -> Result<u8, Error> {
    r.skip(2 + 1);
    let profile = r.u(5) as u8;
    // compatibility flags, the four source flags and the 43 bits of constraints, the inbld bit
    r.skip(32 + 4 + 43 + 1);
    r.skip(8); // general_level_idc
    let n = max_sub_layers_minus1 as usize;
    let mut prof = [false; 8];
    let mut lvl = [false; 8];
    for i in 0..n {
        prof[i] = r.flag();
        lvl[i] = r.flag();
    }
    if n > 0 {
        r.skip(2 * (8 - n));
    }
    for i in 0..n {
        if prof[i] {
            r.skip(88);
        }
        if lvl[i] {
            r.skip(8);
        }
    }
    if r.overrun() {
        return Err(bad("hevc: profile_tier_level cut short"));
    }
    Ok(profile)
}

/// The scaling lists of scaling_list_data( ) (7.3.4, 7.4.5): ScalingList[ sizeId ][ matrixId ]
/// with the DC values of 16x16 and 32x32.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScalingLists {
    /// [sizeId][matrixId]: 16 values for 4x4, 64 for the others (in up-right diagonal order)
    pub lists: [[[u8; 64]; 6]; 4],
    /// [sizeId - 2][matrixId]
    pub dc: [[u8; 6]; 2],
}

/// Table 7-6's default 8x8 lists (intra, inter), in up-right diagonal order.
const DEFAULT_INTRA: [u8; 64] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 16, 17, 16, 17, 18, 17, 18, 18, 17, 18, 21, 19, 20, 21, 20, 19, 21, 24, 22, 22, 24, 24, 22, 22, 24, 25, 25, 27, 30, 27, 25, 25, 29, 31, 35, 35, 31, 29, 36, 41, 44, 41, 36, 47, 54, 54, 47, 65, 70, 65, 88, 88, 115,
];
const DEFAULT_INTER: [u8; 64] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 17, 17, 17, 17, 18, 18, 18, 18, 18, 18, 20, 20, 20, 20, 20, 20, 20, 24, 24, 24, 24, 24, 24, 24, 24, 25, 25, 25, 25, 25, 25, 25, 28, 28, 28, 28, 28, 28, 33, 33, 33, 33, 33, 41, 41, 41, 41, 54, 54, 54, 71, 71, 91,
];

impl Default for ScalingLists {
    /// The default lists (Tables 7-5 and 7-6).
    fn default() -> Self {
        let mut lists = [[[16u8; 64]; 6]; 4];
        for s in lists.iter_mut().skip(1) {
            for (m, l) in s.iter_mut().enumerate() {
                *l = if m < 3 { DEFAULT_INTRA } else { DEFAULT_INTER };
            }
        }
        ScalingLists { lists, dc: [[16; 6]; 2] }
    }
}

/// scaling_list_data( ) (7.3.4).
fn scaling_list_data(r: &mut BitReader) -> Result<ScalingLists, Error> {
    let mut sl = ScalingLists::default();
    for size_id in 0..4 {
        let step = if size_id == 3 { 3 } else { 1 };
        let coef_num = 64.min(1 << (4 + (size_id << 1)));
        let mut m = 0;
        while m < 6 {
            if !r.flag() {
                let delta = r.ue()? as usize;
                if delta * step > m {
                    return Err(bad("hevc: a scaling list predicted from one not there"));
                }
                if delta != 0 {
                    let rm = m - delta * step;
                    sl.lists[size_id][m] = sl.lists[size_id][rm];
                    if size_id > 1 {
                        sl.dc[size_id - 2][m] = sl.dc[size_id - 2][rm];
                    }
                } else {
                    let d = ScalingLists::default();
                    sl.lists[size_id][m] = d.lists[size_id][m];
                    if size_id > 1 {
                        sl.dc[size_id - 2][m] = 16;
                    }
                }
            } else {
                let mut next = 8i32;
                if size_id > 1 {
                    let dc = r.se()?;
                    if !(-7..=247).contains(&dc) {
                        return Err(bad("hevc: scaling_list_dc_coef_minus8 out of range"));
                    }
                    next = dc + 8;
                    sl.dc[size_id - 2][m] = next as u8;
                }
                for i in 0..coef_num {
                    let d = r.se()?;
                    if !(-128..=127).contains(&d) {
                        return Err(bad("hevc: scaling_list_delta_coef out of range"));
                    }
                    next = (next + d + 256) % 256;
                    if next == 0 {
                        return Err(bad("hevc: a scaling list value of 0"));
                    }
                    sl.lists[size_id][m][i] = next as u8;
                }
            }
            m += step;
        }
    }
    // the 32x32 chroma lists (for 4:4:4, 7-50 and 7-51) come from the 16x16 ones
    for m in [1, 2, 4, 5] {
        sl.lists[3][m] = sl.lists[2][m];
        sl.dc[1][m] = sl.dc[0][m];
    }
    if r.overrun() {
        return Err(bad("hevc: scaling_list_data cut short"));
    }
    Ok(sl)
}

/// The colour description of the VUI (E.2.1) and the conformance window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour {
    pub full_range: bool,
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    /// chroma_sample_loc_type_top_field (0 when not given)
    pub chroma_loc: u8,
}

impl Default for Colour {
    fn default() -> Self {
        Colour { full_range: false, primaries: 2, transfer: 2, matrix: 2, chroma_loc: 0 }
    }
}

/// A sequence parameter set (7.3.2.2) with its derived values (7.4.3.2); read whole, the
/// fields only inter prediction needs kept for phai-video's.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Sps {
    pub id: u32,
    pub profile: u8,
    pub max_sub_layers_minus1: u32,
    pub chroma_format_idc: u32,
    pub separate_colour_plane: bool,
    /// ChromaArrayType
    pub chroma_array_type: u32,
    pub width: u32,
    pub height: u32,
    /// left, right, top, bottom in luma samples (already times SubWidthC / SubHeightC)
    pub conf_win: [u32; 4],
    pub bit_depth_y: u32,
    pub bit_depth_c: u32,
    pub log2_max_poc_lsb: u32,
    pub max_dec_pic_buffering: [u32; 8],
    pub max_num_reorder: [u32; 8],
    pub max_latency_increase_plus1: [u32; 8],
    pub log2_min_cb: u32,
    pub log2_ctb: u32,
    pub log2_min_tb: u32,
    pub log2_max_tb: u32,
    pub max_th_depth_inter: u32,
    pub max_th_depth_intra: u32,
    pub scaling_list_enabled: bool,
    pub scaling: Option<ScalingLists>,
    pub amp: bool,
    pub sao: bool,
    pub pcm: bool,
    pub pcm_bit_depth_y: u32,
    pub pcm_bit_depth_c: u32,
    pub log2_min_pcm: u32,
    pub log2_max_pcm: u32,
    pub pcm_loop_filter_disabled: bool,
    pub st_rps: Vec<StRps>,
    pub long_term_refs: bool,
    /// lt_ref_pic_poc_lsb_sps, used_by_curr_pic_lt_sps_flag
    pub lt_sps: Vec<(u32, bool)>,
    pub temporal_mvp: bool,
    pub strong_intra_smoothing: bool,
    pub colour: Colour,
    // range extension (7.3.2.2.2)
    pub transform_skip_rotation: bool,
    pub transform_skip_context: bool,
    pub implicit_rdpcm: bool,
    pub explicit_rdpcm: bool,
    pub extended_precision: bool,
    pub intra_smoothing_disabled: bool,
    pub high_precision_offsets: bool,
    pub persistent_rice_adaptation: bool,
    pub cabac_bypass_alignment: bool,
    // derived
    pub sub_w: u32,
    pub sub_h: u32,
    pub pic_w_ctb: u32,
    pub pic_h_ctb: u32,
}

impl Sps {
    pub fn pic_size_ctb(&self) -> u32 {
        self.pic_w_ctb * self.pic_h_ctb
    }
    /// QpBdOffsetY and QpBdOffsetC (7-4, 7-6)
    pub fn qp_bd_offset_y(&self) -> i32 {
        6 * (self.bit_depth_y as i32 - 8)
    }
    pub fn qp_bd_offset_c(&self) -> i32 {
        6 * (self.bit_depth_c as i32 - 8)
    }
}

/// hrd_parameters( ) (E.2.2), read past.
fn hrd_parameters(r: &mut BitReader, common: bool, max_sub_layers_minus1: u32) -> Result<(), Error> {
    let (mut nal, mut vcl, mut sub_pic) = (false, false, false);
    if common {
        nal = r.flag();
        vcl = r.flag();
        if nal || vcl {
            sub_pic = r.flag();
            if sub_pic {
                r.skip(8 + 5 + 1 + 5);
            }
            r.skip(4 + 4);
            if sub_pic {
                r.skip(4);
            }
            r.skip(5 + 5 + 5);
        }
    }
    for _ in 0..=max_sub_layers_minus1 {
        let fixed_general = r.flag();
        let fixed_within = if fixed_general { true } else { r.flag() };
        let mut low_delay = false;
        if fixed_within {
            r.ue()?;
        } else {
            low_delay = r.flag();
        }
        let cpb_cnt = if low_delay { 1 } else { r.ue()? + 1 };
        if cpb_cnt > 32 {
            return Err(bad("hevc: cpb_cnt_minus1 out of range"));
        }
        for present in [nal, vcl] {
            if present {
                for _ in 0..cpb_cnt {
                    r.ue()?;
                    r.ue()?;
                    if sub_pic {
                        r.ue()?;
                        r.ue()?;
                    }
                    r.skip(1);
                }
            }
        }
        if r.overrun() {
            return Err(bad("hevc: hrd_parameters cut short"));
        }
    }
    Ok(())
}

/// vui_parameters( ) (E.2.1): the colour description kept, the rest read past.
fn vui_parameters(r: &mut BitReader, sps_max_sub_layers_minus1: u32) -> Result<Colour, Error> {
    let mut c = Colour::default();
    if r.flag() {
        let idc = r.u(8);
        if idc == 255 {
            r.skip(32);
        }
    }
    if r.flag() {
        r.skip(1);
    }
    if r.flag() {
        r.skip(3);
        c.full_range = r.flag();
        if r.flag() {
            c.primaries = r.u(8) as u8;
            c.transfer = r.u(8) as u8;
            c.matrix = r.u(8) as u8;
        }
    }
    if r.flag() {
        c.chroma_loc = r.ue()?.min(5) as u8;
        r.ue()?;
    }
    r.skip(3); // neutral_chroma_indication_flag, field_seq_flag, frame_field_info_present_flag
    if r.flag() {
        for _ in 0..4 {
            r.ue()?;
        }
    }
    if r.flag() {
        r.skip(64);
        if r.flag() {
            r.ue()?;
        }
        if r.flag() {
            hrd_parameters(r, true, sps_max_sub_layers_minus1)?;
        }
    }
    if r.flag() {
        r.skip(3);
        for _ in 0..5 {
            r.ue()?;
        }
    }
    if r.overrun() {
        return Err(bad("hevc: vui_parameters cut short"));
    }
    Ok(c)
}

/// seq_parameter_set_rbsp( ) (7.3.2.2).
pub fn parse_sps(rbsp: &[u8]) -> Result<Sps, Error> {
    let mut r = BitReader::new(rbsp);
    r.skip(4); // sps_video_parameter_set_id
    let max_sub_layers_minus1 = r.u(3);
    if max_sub_layers_minus1 > 6 {
        return Err(bad("hevc: sps_max_sub_layers_minus1 above 6"));
    }
    r.skip(1);
    let profile = profile_tier_level(&mut r, max_sub_layers_minus1)?;
    let id = r.ue()?;
    if id > 15 {
        return Err(bad("hevc: sps_seq_parameter_set_id above 15"));
    }
    let chroma_format_idc = r.ue()?;
    if chroma_format_idc > 3 {
        return Err(bad("hevc: chroma_format_idc above 3"));
    }
    let separate_colour_plane = chroma_format_idc == 3 && r.flag();
    let chroma_array_type = if separate_colour_plane { 0 } else { chroma_format_idc };
    let width = r.ue()?;
    let height = r.ue()?;
    let (sub_w, sub_h) = match chroma_array_type {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    let mut conf_win = [0u32; 4];
    if r.flag() {
        for (i, w) in conf_win.iter_mut().enumerate() {
            let v = r.ue()? as u64 * if i < 2 { sub_w } else { sub_h } as u64;
            *w = v.min(u32::MAX as u64) as u32;
        }
    }
    let bit_depth_y = r.ue()? + 8;
    let bit_depth_c = r.ue()? + 8;
    if bit_depth_y > 16 || bit_depth_c > 16 {
        return Err(bad("hevc: a bit depth above 16"));
    }
    let log2_max_poc_lsb = r.ue()? + 4;
    if log2_max_poc_lsb > 16 {
        return Err(bad("hevc: log2_max_pic_order_cnt_lsb_minus4 above 12"));
    }
    let ordering_all = r.flag();
    let mut max_dec_pic_buffering = [0u32; 8];
    let mut max_num_reorder = [0u32; 8];
    let mut max_latency_increase_plus1 = [0u32; 8];
    let first = if ordering_all { 0 } else { max_sub_layers_minus1 };
    for i in first..=max_sub_layers_minus1 {
        let i = i as usize;
        max_dec_pic_buffering[i] = r.ue()?.saturating_add(1).min(16);
        max_num_reorder[i] = r.ue()?.min(16);
        max_latency_increase_plus1[i] = r.ue()?;
    }
    if !ordering_all {
        for i in 0..max_sub_layers_minus1 as usize {
            let m = max_sub_layers_minus1 as usize;
            max_dec_pic_buffering[i] = max_dec_pic_buffering[m];
            max_num_reorder[i] = max_num_reorder[m];
            max_latency_increase_plus1[i] = max_latency_increase_plus1[m];
        }
    }
    let log2_min_cb = r.ue()? + 3;
    let log2_ctb = log2_min_cb + r.ue()?;
    let log2_min_tb = r.ue()? + 2;
    let log2_max_tb = log2_min_tb + r.ue()?;
    // 7.4.3.2: CtbLog2SizeY 4..6, MinCbLog2SizeY at most it, the transforms 4..32 and smaller than the CB
    if !(4..=6).contains(&log2_ctb) || log2_min_cb > log2_ctb || log2_min_tb >= log2_min_cb || log2_max_tb > 5 || log2_max_tb > log2_ctb {
        return Err(bad("hevc: coding or transform block sizes out of range"));
    }
    if width == 0 || height == 0 || width % (1 << log2_min_cb) != 0 || height % (1 << log2_min_cb) != 0 {
        return Err(bad("hevc: a picture size that is no multiple of the coding block"));
    }
    if width as u64 * height as u64 > MAX_LUMA_PS || width > 16888 || height > 16888 {
        return Err(bad("hevc: a picture larger than level 6.2 allows"));
    }
    if conf_win[0] as u64 + conf_win[1] as u64 >= width as u64 || conf_win[2] as u64 + conf_win[3] as u64 >= height as u64 {
        return Err(bad("hevc: a conformance window that leaves nothing"));
    }
    let max_th_depth_inter = r.ue()?;
    let max_th_depth_intra = r.ue()?;
    if max_th_depth_inter > log2_ctb - log2_min_tb || max_th_depth_intra > log2_ctb - log2_min_tb {
        return Err(bad("hevc: max_transform_hierarchy_depth out of range"));
    }
    let scaling_list_enabled = r.flag();
    let mut scaling = None;
    if scaling_list_enabled {
        scaling = Some(if r.flag() { scaling_list_data(&mut r)? } else { ScalingLists::default() });
    }
    let amp = r.flag();
    let sao = r.flag();
    let pcm = r.flag();
    let (mut pcm_bit_depth_y, mut pcm_bit_depth_c, mut log2_min_pcm, mut log2_max_pcm, mut pcm_loop_filter_disabled) = (8, 8, 0, 0, false);
    if pcm {
        pcm_bit_depth_y = r.u(4) + 1;
        pcm_bit_depth_c = r.u(4) + 1;
        log2_min_pcm = r.ue()? + 3;
        log2_max_pcm = log2_min_pcm + r.ue()?;
        pcm_loop_filter_disabled = r.flag();
        if pcm_bit_depth_y > bit_depth_y || pcm_bit_depth_c > bit_depth_c || log2_min_pcm < log2_min_cb || log2_max_pcm > log2_ctb.min(5) {
            return Err(bad("hevc: PCM sizes or depths out of range"));
        }
    }
    let num_st = r.ue()? as usize;
    if num_st > 64 {
        return Err(bad("hevc: num_short_term_ref_pic_sets above 64"));
    }
    let mut st_rps = Vec::with_capacity(num_st);
    for i in 0..num_st {
        let s = st_ref_pic_set(&mut r, i, num_st, &st_rps)?;
        st_rps.push(s);
    }
    let long_term_refs = r.flag();
    let mut lt_sps = Vec::new();
    if long_term_refs {
        let n = r.ue()?;
        if n > 32 {
            return Err(bad("hevc: num_long_term_ref_pics_sps above 32"));
        }
        for _ in 0..n {
            let lsb = r.u(log2_max_poc_lsb);
            lt_sps.push((lsb, r.flag()));
        }
    }
    let temporal_mvp = r.flag();
    let strong_intra_smoothing = r.flag();
    let colour = if r.flag() { vui_parameters(&mut r, max_sub_layers_minus1)? } else { Colour::default() };
    let mut sps = Sps {
        id,
        profile,
        max_sub_layers_minus1,
        chroma_format_idc,
        separate_colour_plane,
        chroma_array_type,
        width,
        height,
        conf_win,
        bit_depth_y,
        bit_depth_c,
        log2_max_poc_lsb,
        max_dec_pic_buffering,
        max_num_reorder,
        max_latency_increase_plus1,
        log2_min_cb,
        log2_ctb,
        log2_min_tb,
        log2_max_tb,
        max_th_depth_inter,
        max_th_depth_intra,
        scaling_list_enabled,
        scaling,
        amp,
        sao,
        pcm,
        pcm_bit_depth_y,
        pcm_bit_depth_c,
        log2_min_pcm,
        log2_max_pcm,
        pcm_loop_filter_disabled,
        st_rps,
        long_term_refs,
        lt_sps,
        temporal_mvp,
        strong_intra_smoothing,
        colour,
        transform_skip_rotation: false,
        transform_skip_context: false,
        implicit_rdpcm: false,
        explicit_rdpcm: false,
        extended_precision: false,
        intra_smoothing_disabled: false,
        high_precision_offsets: false,
        persistent_rice_adaptation: false,
        cabac_bypass_alignment: false,
        sub_w,
        sub_h,
        pic_w_ctb: width.div_ceil(1 << log2_ctb),
        pic_h_ctb: height.div_ceil(1 << log2_ctb),
    };
    if r.flag() {
        let range = r.flag();
        let multilayer = r.flag();
        let three_d = r.flag();
        let scc = r.flag();
        r.skip(4);
        if range {
            sps.transform_skip_rotation = r.flag();
            sps.transform_skip_context = r.flag();
            sps.implicit_rdpcm = r.flag();
            sps.explicit_rdpcm = r.flag();
            sps.extended_precision = r.flag();
            sps.intra_smoothing_disabled = r.flag();
            sps.high_precision_offsets = r.flag();
            sps.persistent_rice_adaptation = r.flag();
            sps.cabac_bypass_alignment = r.flag();
        }
        if multilayer || three_d || scc {
            return Err(Error::Unsupported("hevc: the multilayer, 3D or screen content extensions"));
        }
    }
    if r.overrun() {
        return Err(bad("hevc: a sequence parameter set cut short"));
    }
    Ok(sps)
}

/// A picture parameter set (7.3.2.3), read whole (the fields only inter prediction needs
/// kept for phai-video's).
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Pps {
    pub id: u32,
    pub sps_id: u32,
    pub dependent_slice_segments: bool,
    pub output_flag_present: bool,
    pub num_extra_slice_header_bits: u32,
    pub sign_data_hiding: bool,
    pub cabac_init_present: bool,
    pub num_ref_idx_l0_default: u32,
    pub num_ref_idx_l1_default: u32,
    pub init_qp: i32,
    pub constrained_intra_pred: bool,
    pub transform_skip: bool,
    pub cu_qp_delta: bool,
    pub diff_cu_qp_delta_depth: u32,
    pub cb_qp_offset: i32,
    pub cr_qp_offset: i32,
    pub slice_chroma_qp_offsets_present: bool,
    pub weighted_pred: bool,
    pub weighted_bipred: bool,
    pub transquant_bypass: bool,
    pub tiles: bool,
    pub entropy_coding_sync: bool,
    pub num_tile_columns: u32,
    pub num_tile_rows: u32,
    pub uniform_spacing: bool,
    pub column_widths: Vec<u32>,
    pub row_heights: Vec<u32>,
    pub loop_filter_across_tiles: bool,
    pub loop_filter_across_slices: bool,
    pub deblocking_control_present: bool,
    pub deblocking_override_enabled: bool,
    pub deblocking_disabled: bool,
    pub beta_offset_div2: i32,
    pub tc_offset_div2: i32,
    pub scaling: Option<ScalingLists>,
    pub lists_modification_present: bool,
    pub log2_parallel_merge_level: u32,
    pub slice_header_extension_present: bool,
    // range extension (7.3.2.3.2)
    pub log2_max_transform_skip_size: u32,
    pub cross_component_prediction: bool,
    pub chroma_qp_offset_list_enabled: bool,
    pub diff_cu_chroma_qp_offset_depth: u32,
    pub cb_qp_offset_list: Vec<i32>,
    pub cr_qp_offset_list: Vec<i32>,
    pub log2_sao_offset_scale_luma: u32,
    pub log2_sao_offset_scale_chroma: u32,
}

/// pic_parameter_set_rbsp( ) (7.3.2.3); the tiles are checked against the SPS later (Tiles::new).
pub fn parse_pps(rbsp: &[u8]) -> Result<Pps, Error> {
    let mut r = BitReader::new(rbsp);
    let id = r.ue()?;
    let sps_id = r.ue()?;
    if id > 63 || sps_id > 15 {
        return Err(bad("hevc: a parameter set id out of range"));
    }
    let dependent_slice_segments = r.flag();
    let output_flag_present = r.flag();
    let num_extra_slice_header_bits = r.u(3);
    let sign_data_hiding = r.flag();
    let cabac_init_present = r.flag();
    let num_ref_idx_l0_default = r.ue()? + 1;
    let num_ref_idx_l1_default = r.ue()? + 1;
    if num_ref_idx_l0_default > 15 || num_ref_idx_l1_default > 15 {
        return Err(bad("hevc: num_ref_idx_default_active out of range"));
    }
    let init_qp = 26 + r.se()?;
    if !(-38..=51).contains(&init_qp) {
        return Err(bad("hevc: init_qp_minus26 out of range"));
    }
    let constrained_intra_pred = r.flag();
    let transform_skip = r.flag();
    let cu_qp_delta = r.flag();
    let diff_cu_qp_delta_depth = if cu_qp_delta { r.ue()? } else { 0 };
    if diff_cu_qp_delta_depth > 3 {
        return Err(bad("hevc: diff_cu_qp_delta_depth out of range"));
    }
    let cb_qp_offset = r.se()?;
    let cr_qp_offset = r.se()?;
    if !(-12..=12).contains(&cb_qp_offset) || !(-12..=12).contains(&cr_qp_offset) {
        return Err(bad("hevc: pps chroma qp offsets out of range"));
    }
    let slice_chroma_qp_offsets_present = r.flag();
    let weighted_pred = r.flag();
    let weighted_bipred = r.flag();
    let transquant_bypass = r.flag();
    let tiles = r.flag();
    let entropy_coding_sync = r.flag();
    let (mut num_tile_columns, mut num_tile_rows, mut uniform_spacing) = (1, 1, true);
    let (mut column_widths, mut row_heights) = (Vec::new(), Vec::new());
    let mut loop_filter_across_tiles = true;
    if tiles {
        num_tile_columns = r.ue()? + 1;
        num_tile_rows = r.ue()? + 1;
        if num_tile_columns > 20 || num_tile_rows > 22 {
            return Err(bad("hevc: more tiles than level 6.2 allows"));
        }
        uniform_spacing = r.flag();
        if !uniform_spacing {
            for _ in 0..num_tile_columns - 1 {
                column_widths.push(r.ue()?.saturating_add(1));
            }
            for _ in 0..num_tile_rows - 1 {
                row_heights.push(r.ue()?.saturating_add(1));
            }
        }
        loop_filter_across_tiles = r.flag();
    }
    let loop_filter_across_slices = r.flag();
    let deblocking_control_present = r.flag();
    let (mut deblocking_override_enabled, mut deblocking_disabled, mut beta_offset_div2, mut tc_offset_div2) = (false, false, 0, 0);
    if deblocking_control_present {
        deblocking_override_enabled = r.flag();
        deblocking_disabled = r.flag();
        if !deblocking_disabled {
            beta_offset_div2 = r.se()?;
            tc_offset_div2 = r.se()?;
            if !(-6..=6).contains(&beta_offset_div2) || !(-6..=6).contains(&tc_offset_div2) {
                return Err(bad("hevc: deblocking offsets out of range"));
            }
        }
    }
    let scaling = if r.flag() { Some(scaling_list_data(&mut r)?) } else { None };
    let lists_modification_present = r.flag();
    let log2_parallel_merge_level = r.ue()? + 2;
    if log2_parallel_merge_level > 6 {
        return Err(bad("hevc: log2_parallel_merge_level out of range"));
    }
    let slice_header_extension_present = r.flag();
    let mut pps = Pps {
        id,
        sps_id,
        dependent_slice_segments,
        output_flag_present,
        num_extra_slice_header_bits,
        sign_data_hiding,
        cabac_init_present,
        num_ref_idx_l0_default,
        num_ref_idx_l1_default,
        init_qp,
        constrained_intra_pred,
        transform_skip,
        cu_qp_delta,
        diff_cu_qp_delta_depth,
        cb_qp_offset,
        cr_qp_offset,
        slice_chroma_qp_offsets_present,
        weighted_pred,
        weighted_bipred,
        transquant_bypass,
        tiles,
        entropy_coding_sync,
        num_tile_columns,
        num_tile_rows,
        uniform_spacing,
        column_widths,
        row_heights,
        loop_filter_across_tiles,
        loop_filter_across_slices,
        deblocking_control_present,
        deblocking_override_enabled,
        deblocking_disabled,
        beta_offset_div2,
        tc_offset_div2,
        scaling,
        lists_modification_present,
        log2_parallel_merge_level,
        slice_header_extension_present,
        log2_max_transform_skip_size: 2,
        cross_component_prediction: false,
        chroma_qp_offset_list_enabled: false,
        diff_cu_chroma_qp_offset_depth: 0,
        cb_qp_offset_list: Vec::new(),
        cr_qp_offset_list: Vec::new(),
        log2_sao_offset_scale_luma: 0,
        log2_sao_offset_scale_chroma: 0,
    };
    if r.flag() {
        let range = r.flag();
        let multilayer = r.flag();
        let three_d = r.flag();
        let scc = r.flag();
        r.skip(4);
        if range {
            if pps.transform_skip {
                pps.log2_max_transform_skip_size = r.ue()? + 2;
                if pps.log2_max_transform_skip_size > 5 {
                    return Err(bad("hevc: log2_max_transform_skip_block_size out of range"));
                }
            }
            pps.cross_component_prediction = r.flag();
            pps.chroma_qp_offset_list_enabled = r.flag();
            if pps.chroma_qp_offset_list_enabled {
                pps.diff_cu_chroma_qp_offset_depth = r.ue()?;
                let n = r.ue()? + 1;
                if n > 6 || pps.diff_cu_chroma_qp_offset_depth > 3 {
                    return Err(bad("hevc: the chroma qp offset list out of range"));
                }
                for _ in 0..n {
                    let cb = r.se()?;
                    let cr = r.se()?;
                    if !(-12..=12).contains(&cb) || !(-12..=12).contains(&cr) {
                        return Err(bad("hevc: a chroma qp offset out of range"));
                    }
                    pps.cb_qp_offset_list.push(cb);
                    pps.cr_qp_offset_list.push(cr);
                }
            }
            pps.log2_sao_offset_scale_luma = r.ue()?;
            pps.log2_sao_offset_scale_chroma = r.ue()?;
            if pps.log2_sao_offset_scale_luma > 6 || pps.log2_sao_offset_scale_chroma > 6 {
                return Err(bad("hevc: log2_sao_offset_scale out of range"));
            }
        }
        if multilayer || three_d || scc {
            return Err(Error::Unsupported("hevc: the multilayer, 3D or screen content extensions"));
        }
    }
    if r.overrun() {
        return Err(bad("hevc: a picture parameter set cut short"));
    }
    Ok(pps)
}

/// The tiles of a PPS over its SPS's picture (6.5.1, 6.5.2): the scans between CTB raster and
/// tile order, each CTB's tile, and the z-scan order of every 4x4 block.
#[derive(Clone, Debug)]
pub struct Tiles {
    pub rs_to_ts: Vec<u32>,
    pub ts_to_rs: Vec<u32>,
    /// TileId[ ctbAddrTs ]
    pub tile_id: Vec<u32>,
    /// MinTbAddrZs at 4x4 luma blocks (a refinement of the spec's MinTb grid: the same order)
    pub zs: Vec<u32>,
    /// the 4x4 grid's width and height
    pub w4: usize,
}

impl Tiles {
    pub fn new(sps: &Sps, pps: &Pps) -> Result<Tiles, Error> {
        let (wc, hc) = (sps.pic_w_ctb, sps.pic_h_ctb);
        let (nc, nr) = (pps.num_tile_columns, pps.num_tile_rows);
        if nc > wc || nr > hc {
            return Err(bad("hevc: more tile columns or rows than CTBs"));
        }
        let mut col_w = vec![0u32; nc as usize];
        let mut row_h = vec![0u32; nr as usize];
        if pps.uniform_spacing {
            for i in 0..nc {
                col_w[i as usize] = ((i + 1) * wc) / nc - (i * wc) / nc;
            }
            for j in 0..nr {
                row_h[j as usize] = ((j + 1) * hc) / nr - (j * hc) / nr;
            }
        } else {
            let mut left = wc as i64;
            for i in 0..nc as usize - 1 {
                col_w[i] = pps.column_widths[i];
                left -= col_w[i] as i64;
            }
            let mut top = hc as i64;
            for j in 0..nr as usize - 1 {
                row_h[j] = pps.row_heights[j];
                top -= row_h[j] as i64;
            }
            if left <= 0 || top <= 0 {
                return Err(bad("hevc: tile columns or rows wider than the picture"));
            }
            col_w[nc as usize - 1] = left as u32;
            row_h[nr as usize - 1] = top as u32;
        }
        let mut col_bd = vec![0u32; nc as usize + 1];
        for i in 0..nc as usize {
            col_bd[i + 1] = col_bd[i] + col_w[i];
        }
        let mut row_bd = vec![0u32; nr as usize + 1];
        for j in 0..nr as usize {
            row_bd[j + 1] = row_bd[j] + row_h[j];
        }
        let n = (wc * hc) as usize;
        let mut rs_to_ts = vec![0u32; n];
        let mut tile_x = vec![0usize; wc as usize];
        for x in 0..wc {
            tile_x[x as usize] = (0..nc as usize).rev().find(|&i| x >= col_bd[i]).unwrap_or(0);
        }
        let mut tile_y = vec![0usize; hc as usize];
        for y in 0..hc {
            tile_y[y as usize] = (0..nr as usize).rev().find(|&j| y >= row_bd[j]).unwrap_or(0);
        }
        for rs in 0..n as u32 {
            let (tbx, tby) = (rs % wc, rs / wc);
            let (tx, ty) = (tile_x[tbx as usize], tile_y[tby as usize]);
            let mut v = 0u32;
            for i in 0..tx {
                v += row_h[ty] * col_w[i];
            }
            for j in 0..ty {
                v += wc * row_h[j];
            }
            v += (tby - row_bd[ty]) * col_w[tx] + tbx - col_bd[tx];
            rs_to_ts[rs as usize] = v;
        }
        let mut ts_to_rs = vec![0u32; n];
        for rs in 0..n {
            ts_to_rs[rs_to_ts[rs] as usize] = rs as u32;
        }
        let mut tile_id = vec![0u32; n];
        let mut t = 0u32;
        for j in 0..nr as usize {
            for i in 0..nc as usize {
                for y in row_bd[j]..row_bd[j + 1] {
                    for x in col_bd[i]..col_bd[i + 1] {
                        tile_id[rs_to_ts[(y * wc + x) as usize] as usize] = t;
                    }
                }
                t += 1;
            }
        }
        // 6.5.2 at 4x4
        let shift = sps.log2_ctb - 2;
        let (w4, h4) = ((wc << shift) as usize, (hc << shift) as usize);
        let mut zs = vec![0u32; w4 * h4];
        for y in 0..h4 {
            for x in 0..w4 {
                let ctb = (y >> shift) * wc as usize + (x >> shift);
                let mut p = rs_to_ts[ctb] << (2 * shift);
                for i in 0..shift {
                    let m = 1usize << i;
                    p += (if m & x != 0 { m * m } else { 0 } + if m & y != 0 { 2 * m * m } else { 0 }) as u32;
                }
                zs[y * w4 + x] = p;
            }
        }
        Ok(Tiles { rs_to_ts, ts_to_rs, tile_id, zs, w4 })
    }
}
