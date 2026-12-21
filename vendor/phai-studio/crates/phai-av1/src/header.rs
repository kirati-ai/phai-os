//! The frame header (spec 5.9 and its semantics 6.8): uncompressed_header() read field by field,
//! with what it computes on the way (frame size and superres, tile info, quantizer and
//! segmentation, loop filter, CDEF and loop restoration settings, skip mode frames, global
//! motion, film grain), and set_frame_refs (7.8).

use super::bits::BitReader;
use super::consts::*;
use super::obu::SequenceHeader;
use super::tables::*;
use super::Error;

/// Film grain parameters (5.9.30), kept with each reference (save_grain_params).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilmGrain {
    pub apply_grain: bool,
    pub grain_seed: u32,
    pub update_grain: bool,
    pub num_y_points: usize,
    pub point_y_value: [u8; 16],
    pub point_y_scaling: [u8; 16],
    pub chroma_scaling_from_luma: bool,
    pub num_cb_points: usize,
    pub point_cb_value: [u8; 16],
    pub point_cb_scaling: [u8; 16],
    pub num_cr_points: usize,
    pub point_cr_value: [u8; 16],
    pub point_cr_scaling: [u8; 16],
    pub grain_scaling_minus_8: u32,
    pub ar_coeff_lag: u32,
    pub ar_coeffs_y_plus_128: [u8; 24],
    pub ar_coeffs_cb_plus_128: [u8; 25],
    pub ar_coeffs_cr_plus_128: [u8; 25],
    pub ar_coeff_shift_minus_6: u32,
    pub grain_scale_shift: u32,
    pub cb_mult: u32,
    pub cb_luma_mult: u32,
    pub cb_offset: u32,
    pub cr_mult: u32,
    pub cr_luma_mult: u32,
    pub cr_offset: u32,
    pub overlap_flag: bool,
    pub clip_to_restricted_range: bool,
}

/// What a frame header reads of a reference slot (the Ref* arrays of 7.20 and the saved
/// parameters loaded by load_previous).
#[derive(Clone, Debug, Default)]
pub struct RefInfo {
    pub valid: bool,
    pub frame_id: u32,
    pub upscaled_width: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    pub render_width: u32,
    pub render_height: u32,
    pub mi_cols: usize,
    pub mi_rows: usize,
    pub frame_type: u8,
    pub order_hint: u32,
    pub bit_depth: u32,
    pub subsampling_x: bool,
    pub subsampling_y: bool,
    pub showable: bool,
    pub gm_params: [[i32; 6]; 8],
    pub lf_ref_deltas: [i32; 8],
    pub lf_mode_deltas: [i32; 2],
    pub feature_enabled: [[bool; 8]; 8],
    pub feature_data: [[i32; 8]; 8],
    pub grain: FilmGrain,
}

/// The default global motion parameters (identity).
pub const DEFAULT_GM: [i32; 6] = [0, 0, 1 << WARPEDMODEL_PREC_BITS, 0, 0, 1 << WARPEDMODEL_PREC_BITS];
const DEFAULT_LF_REF_DELTAS: [i32; 8] = [1, 0, 0, 0, -1, 0, -1, -1];

#[derive(Clone, Debug, Default)]
pub struct FrameHeader {
    pub show_existing_frame: bool,
    pub frame_to_show_map_idx: usize,
    pub frame_type: u8,
    pub frame_is_intra: bool,
    pub show_frame: bool,
    pub showable_frame: bool,
    pub error_resilient_mode: bool,
    pub disable_cdf_update: bool,
    pub allow_screen_content_tools: bool,
    pub force_integer_mv: bool,
    pub current_frame_id: u32,
    pub frame_size_override_flag: bool,
    pub order_hint: u32,
    pub primary_ref_frame: usize,
    pub refresh_frame_flags: u32,
    pub allow_intrabc: bool,
    pub ref_frame_idx: [usize; REFS_PER_FRAME],
    pub allow_high_precision_mv: bool,
    pub is_motion_mode_switchable: bool,
    pub use_ref_frame_mvs: bool,
    pub interpolation_filter: u8,
    pub disable_frame_end_update_cdf: bool,
    // frame size
    pub frame_width: u32,
    pub frame_height: u32,
    pub upscaled_width: u32,
    pub render_width: u32,
    pub render_height: u32,
    pub use_superres: bool,
    pub superres_denom: u32,
    pub mi_cols: usize,
    pub mi_rows: usize,
    // order hints of the references (indexed by reference frame, LAST_FRAME..ALTREF_FRAME)
    pub order_hints: [u32; 8],
    pub ref_frame_sign_bias: [bool; 8],
    // tile info
    pub tile_cols: usize,
    pub tile_rows: usize,
    pub tile_cols_log2: u32,
    pub tile_rows_log2: u32,
    pub mi_col_starts: Vec<usize>,
    pub mi_row_starts: Vec<usize>,
    pub context_update_tile_id: usize,
    pub tile_size_bytes: u32,
    // quantization
    pub base_q_idx: i32,
    pub delta_q_y_dc: i32,
    pub delta_q_u_dc: i32,
    pub delta_q_u_ac: i32,
    pub delta_q_v_dc: i32,
    pub delta_q_v_ac: i32,
    pub using_qmatrix: bool,
    pub qm_y: u32,
    pub qm_u: u32,
    pub qm_v: u32,
    pub seg_qm_level: [[u32; 8]; 3],
    pub delta_q_present: bool,
    pub delta_q_res: u32,
    pub delta_lf_present: bool,
    pub delta_lf_res: u32,
    pub delta_lf_multi: bool,
    // segmentation
    pub segmentation_enabled: bool,
    pub segmentation_update_map: bool,
    pub segmentation_temporal_update: bool,
    pub segmentation_update_data: bool,
    pub feature_enabled: [[bool; 8]; 8],
    pub feature_data: [[i32; 8]; 8],
    pub seg_id_pre_skip: bool,
    pub last_active_seg_id: usize,
    pub lossless_array: [bool; 8],
    pub coded_lossless: bool,
    pub all_lossless: bool,
    // loop filter
    pub loop_filter_level: [i32; 4],
    pub loop_filter_sharpness: i32,
    pub loop_filter_delta_enabled: bool,
    pub loop_filter_ref_deltas: [i32; 8],
    pub loop_filter_mode_deltas: [i32; 2],
    // cdef
    pub cdef_damping: i32,
    pub cdef_bits: u32,
    pub cdef_y_pri_strength: [i32; 8],
    pub cdef_y_sec_strength: [i32; 8],
    pub cdef_uv_pri_strength: [i32; 8],
    pub cdef_uv_sec_strength: [i32; 8],
    // loop restoration
    pub frame_restoration_type: [u8; 3],
    pub loop_restoration_size: [usize; 3],
    pub uses_lr: bool,
    pub tx_mode: u8,
    pub reference_select: bool,
    pub skip_mode_present: bool,
    pub skip_mode_frame: [i8; 2],
    pub allow_warped_motion: bool,
    pub reduced_tx_set: bool,
    pub gm_type: [u8; 8],
    pub gm_params: [[i32; 6]; 8],
    pub prev_gm_params: [[i32; 6]; 8],
    pub film_grain: FilmGrain,
    /// The bytes the header took in its OBU (for OBU_FRAME: where the tile group starts).
    pub header_bytes: usize,
    /// The temporal and spatial layer of the frame (from its OBU extension).
    pub temporal_id: u32,
    pub spatial_id: u32,
}

impl FrameHeader {
    /// get_relative_dist (5.9.3).
    pub fn relative_dist(seq: &SequenceHeader, a: u32, b: u32) -> i32 {
        if !seq.enable_order_hint {
            return 0;
        }
        let diff = a as i32 - b as i32;
        let m = 1i32 << (seq.order_hint_bits - 1);
        (diff & (m - 1)) - (diff & m)
    }

    /// get_qindex (7.12.2).
    pub fn qindex(&self, ignore_delta_q: bool, segment_id: usize, current_q_index: i32) -> i32 {
        if self.segmentation_enabled && self.feature_enabled[segment_id][SEG_LVL_ALT_Q] {
            let data = self.feature_data[segment_id][SEG_LVL_ALT_Q];
            let mut q = self.base_q_idx + data;
            if !ignore_delta_q && self.delta_q_present {
                q = current_q_index + data;
            }
            q.clamp(0, 255)
        } else if !ignore_delta_q && self.delta_q_present {
            current_q_index
        } else {
            self.base_q_idx
        }
    }

    pub fn sb_size(&self, seq: &SequenceHeader) -> usize {
        if seq.use_128x128_superblock {
            BLOCK_128X128
        } else {
            BLOCK_64X64
        }
    }
}

/// What the header changes in the decoder's reference bookkeeping besides itself (RefValid and
/// RefOrderHint, cleared by a shown key frame, and RefValid by ref_order_hint).
pub struct RefChanges {
    pub valid: [bool; 8],
    pub order_hint: [u32; 8],
}

/// uncompressed_header (5.9.2). `refs` are the eight slots as they are now.
pub fn parse(seq: &SequenceHeader, refs: &[RefInfo; 8], data: &[u8], temporal_id: u32, spatial_id: u32) -> Result<(FrameHeader, RefChanges), Error> {
    let mut r = BitReader::new(data);
    let mut h = FrameHeader { temporal_id, spatial_id, ..Default::default() };
    let mut valid: [bool; 8] = std::array::from_fn(|i| refs[i].valid);
    let mut ref_order_hint: [u32; 8] = std::array::from_fn(|i| refs[i].order_hint);
    let id_len = if seq.frame_id_numbers_present { seq.additional_frame_id_length + seq.delta_frame_id_length + 1 } else { 0 };
    let all_frames = (1u32 << NUM_REF_FRAMES) - 1;
    if seq.reduced_still_picture_header {
        h.frame_type = KEY_FRAME;
        h.frame_is_intra = true;
        h.show_frame = true;
        h.showable_frame = false;
    } else {
        h.show_existing_frame = r.flag()?;
        if h.show_existing_frame {
            h.frame_to_show_map_idx = r.f(3)? as usize;
            if seq.decoder_model_info_present && !seq.equal_picture_interval {
                r.f(seq.frame_presentation_time_length)?;
            }
            h.refresh_frame_flags = 0;
            if seq.frame_id_numbers_present {
                r.f(id_len)?; // display_frame_id
            }
            let slot = &refs[h.frame_to_show_map_idx];
            if !slot.valid {
                return Err(Error::Bad("show_existing_frame of an empty reference"));
            }
            h.frame_type = slot.frame_type;
            if h.frame_type == KEY_FRAME {
                h.refresh_frame_flags = all_frames;
            }
            if seq.film_grain_params_present {
                h.film_grain = slot.grain.clone();
            }
            h.show_frame = true;
            h.header_bytes = r.position().div_ceil(8);
            return Ok((h, RefChanges { valid, order_hint: ref_order_hint }));
        }
        h.frame_type = r.f(2)? as u8;
        h.frame_is_intra = h.frame_type == INTRA_ONLY_FRAME || h.frame_type == KEY_FRAME;
        h.show_frame = r.flag()?;
        if h.show_frame && seq.decoder_model_info_present && !seq.equal_picture_interval {
            r.f(seq.frame_presentation_time_length)?;
        }
        h.showable_frame = if h.show_frame { h.frame_type != KEY_FRAME } else { r.flag()? };
        h.error_resilient_mode = if h.frame_type == SWITCH_FRAME || (h.frame_type == KEY_FRAME && h.show_frame) { true } else { r.flag()? };
    }
    if h.frame_type == KEY_FRAME && h.show_frame {
        for i in 0..NUM_REF_FRAMES {
            valid[i] = false;
            ref_order_hint[i] = 0;
        }
        for i in 0..REFS_PER_FRAME {
            h.order_hints[LAST_FRAME as usize + i] = 0;
        }
    }
    h.disable_cdf_update = r.flag()?;
    h.allow_screen_content_tools = if seq.seq_force_screen_content_tools == SELECT_SCREEN_CONTENT_TOOLS { r.flag()? } else { seq.seq_force_screen_content_tools != 0 };
    if h.allow_screen_content_tools {
        h.force_integer_mv = if seq.seq_force_integer_mv == SELECT_INTEGER_MV { r.flag()? } else { seq.seq_force_integer_mv != 0 };
    }
    if h.frame_is_intra {
        h.force_integer_mv = true;
    }
    if seq.frame_id_numbers_present {
        h.current_frame_id = r.f(id_len)?;
        // mark_ref_frames (5.9.4)
        let diff_len = seq.delta_frame_id_length;
        for i in 0..NUM_REF_FRAMES {
            let id = refs[i].frame_id as i64;
            let cur = h.current_frame_id as i64;
            if cur > (1 << diff_len) {
                if id > cur || id < cur - (1 << diff_len) {
                    valid[i] = false;
                }
            } else if id > cur && id < (1i64 << id_len) + cur - (1 << diff_len) {
                valid[i] = false;
            }
        }
    }
    h.frame_size_override_flag = if h.frame_type == SWITCH_FRAME {
        true
    } else if seq.reduced_still_picture_header {
        false
    } else {
        r.flag()?
    };
    h.order_hint = r.f(seq.order_hint_bits)?;
    h.primary_ref_frame = if h.frame_is_intra || h.error_resilient_mode { PRIMARY_REF_NONE } else { r.f(3)? as usize };
    if seq.decoder_model_info_present && r.flag()? {
        // buffer_removal_time for each operating point that has a decoder model and this layer
        for op in 0..seq.operating_points {
            if seq.decoder_model_present_for_op[op] {
                let idc = seq.operating_point_idc[op];
                let in_t = (idc >> temporal_id) & 1 == 1;
                let in_s = (idc >> (spatial_id + 8)) & 1 == 1;
                if idc == 0 || (in_t && in_s) {
                    r.f(seq.buffer_removal_time_length)?;
                }
            }
        }
    }
    h.refresh_frame_flags = if h.frame_type == SWITCH_FRAME || (h.frame_type == KEY_FRAME && h.show_frame) { all_frames } else { r.f(8)? };
    if (!h.frame_is_intra || h.refresh_frame_flags != all_frames) && h.error_resilient_mode && seq.enable_order_hint {
        for i in 0..NUM_REF_FRAMES {
            let hint = r.f(seq.order_hint_bits)?;
            if hint != ref_order_hint[i] {
                valid[i] = false;
            }
        }
    }
    if h.frame_is_intra {
        frame_size(&mut r, seq, &mut h)?;
        render_size(&mut r, &mut h)?;
        if h.allow_screen_content_tools && h.upscaled_width == h.frame_width {
            h.allow_intrabc = r.flag()?;
        }
    } else {
        let mut short_signaling = false;
        if seq.enable_order_hint {
            short_signaling = r.flag()?;
            if short_signaling {
                let last = r.f(3)? as usize;
                let gold = r.f(3)? as usize;
                h.ref_frame_idx = set_frame_refs(seq, &ref_order_hint, h.order_hint, last, gold);
            }
        }
        for i in 0..REFS_PER_FRAME {
            if !short_signaling {
                h.ref_frame_idx[i] = r.f(3)? as usize;
            }
            if seq.frame_id_numbers_present {
                r.f(seq.delta_frame_id_length)?; // delta_frame_id_minus_1
            }
        }
        for i in 0..REFS_PER_FRAME {
            if !refs[h.ref_frame_idx[i]].valid {
                return Err(Error::Bad("an inter frame refers to an empty reference"));
            }
        }
        if h.frame_size_override_flag && !h.error_resilient_mode {
            // frame_size_with_refs (5.9.7)
            let mut found = false;
            for i in 0..REFS_PER_FRAME {
                if r.flag()? {
                    let s = &refs[h.ref_frame_idx[i]];
                    h.upscaled_width = s.upscaled_width;
                    h.frame_width = h.upscaled_width;
                    h.frame_height = s.frame_height;
                    h.render_width = s.render_width;
                    h.render_height = s.render_height;
                    found = true;
                    break;
                }
            }
            if !found {
                frame_size(&mut r, seq, &mut h)?;
                render_size(&mut r, &mut h)?;
            } else {
                superres_params(&mut r, seq, &mut h)?;
                compute_image_size(&mut h);
            }
        } else {
            frame_size(&mut r, seq, &mut h)?;
            render_size(&mut r, &mut h)?;
        }
        h.allow_high_precision_mv = if h.force_integer_mv { false } else { r.flag()? };
        // read_interpolation_filter (5.9.10)
        h.interpolation_filter = if r.flag()? { SWITCHABLE } else { r.f(2)? as u8 };
        h.is_motion_mode_switchable = r.flag()?;
        h.use_ref_frame_mvs = if h.error_resilient_mode || !seq.enable_ref_frame_mvs { false } else { r.flag()? };
        for i in 0..REFS_PER_FRAME {
            let rf = LAST_FRAME as usize + i;
            let hint = ref_order_hint[h.ref_frame_idx[i]];
            h.order_hints[rf] = hint;
            h.ref_frame_sign_bias[rf] = seq.enable_order_hint && FrameHeader::relative_dist(seq, hint, h.order_hint) > 0;
        }
    }
    h.disable_frame_end_update_cdf = if seq.reduced_still_picture_header || h.disable_cdf_update { true } else { r.flag()? };
    // setup_past_independence or load_previous: the parameters later fields are read against
    if h.primary_ref_frame == PRIMARY_REF_NONE {
        h.prev_gm_params = [DEFAULT_GM; 8];
        h.loop_filter_ref_deltas = DEFAULT_LF_REF_DELTAS;
        h.loop_filter_mode_deltas = [0; 2];
        h.loop_filter_delta_enabled = true;
    } else {
        let prev = &refs[h.ref_frame_idx[h.primary_ref_frame]];
        h.prev_gm_params = prev.gm_params;
        h.loop_filter_ref_deltas = prev.lf_ref_deltas;
        h.loop_filter_mode_deltas = prev.lf_mode_deltas;
        h.feature_enabled = prev.feature_enabled;
        h.feature_data = prev.feature_data;
    }
    tile_info(&mut r, seq, &mut h)?;
    quantization_params(&mut r, seq, &mut h)?;
    segmentation_params(&mut r, &mut h)?;
    // delta_q_params (5.9.17)
    if h.base_q_idx > 0 {
        h.delta_q_present = r.flag()?;
    }
    if h.delta_q_present {
        h.delta_q_res = r.f(2)?;
    }
    // delta_lf_params (5.9.18)
    if h.delta_q_present {
        if !h.allow_intrabc {
            h.delta_lf_present = r.flag()?;
        }
        if h.delta_lf_present {
            h.delta_lf_res = r.f(2)?;
            h.delta_lf_multi = r.flag()?;
        }
    }
    h.coded_lossless = true;
    for seg in 0..MAX_SEGMENTS {
        let q = h.qindex(true, seg, h.base_q_idx);
        let lossless = q == 0 && h.delta_q_y_dc == 0 && h.delta_q_u_ac == 0 && h.delta_q_u_dc == 0 && h.delta_q_v_ac == 0 && h.delta_q_v_dc == 0;
        h.lossless_array[seg] = lossless;
        if !lossless {
            h.coded_lossless = false;
        }
        if h.using_qmatrix {
            if lossless {
                h.seg_qm_level[0][seg] = 15;
                h.seg_qm_level[1][seg] = 15;
                h.seg_qm_level[2][seg] = 15;
            } else {
                h.seg_qm_level[0][seg] = h.qm_y;
                h.seg_qm_level[1][seg] = h.qm_u;
                h.seg_qm_level[2][seg] = h.qm_v;
            }
        }
    }
    h.all_lossless = h.coded_lossless && h.frame_width == h.upscaled_width;
    loop_filter_params(&mut r, seq, &mut h)?;
    cdef_params(&mut r, seq, &mut h)?;
    lr_params(&mut r, seq, &mut h)?;
    // read_tx_mode (5.9.21)
    h.tx_mode = if h.coded_lossless {
        ONLY_4X4
    } else if r.flag()? {
        TX_MODE_SELECT
    } else {
        TX_MODE_LARGEST
    };
    // frame_reference_mode (5.9.23)
    h.reference_select = if h.frame_is_intra { false } else { r.flag()? };
    skip_mode_params(&mut r, seq, &mut h, &ref_order_hint)?;
    h.allow_warped_motion = if h.frame_is_intra || h.error_resilient_mode || !seq.enable_warped_motion { false } else { r.flag()? };
    h.reduced_tx_set = r.flag()?;
    global_motion_params(&mut r, &mut h)?;
    film_grain_params(&mut r, seq, refs, &mut h)?;
    h.header_bytes = r.position().div_ceil(8);
    Ok((h, RefChanges { valid, order_hint: ref_order_hint }))
}

/// frame_size (5.9.5).
fn frame_size(r: &mut BitReader, seq: &SequenceHeader, h: &mut FrameHeader) -> Result<(), Error> {
    if h.frame_size_override_flag {
        h.frame_width = r.f(seq.frame_width_bits)? + 1;
        h.frame_height = r.f(seq.frame_height_bits)? + 1;
    } else {
        h.frame_width = seq.max_frame_width;
        h.frame_height = seq.max_frame_height;
    }
    superres_params(r, seq, h)?;
    compute_image_size(h);
    Ok(())
}

/// superres_params (5.9.8).
fn superres_params(r: &mut BitReader, seq: &SequenceHeader, h: &mut FrameHeader) -> Result<(), Error> {
    h.use_superres = if seq.enable_superres { r.flag()? } else { false };
    h.superres_denom = if h.use_superres { r.f(SUPERRES_DENOM_BITS)? + SUPERRES_DENOM_MIN } else { SUPERRES_NUM };
    h.upscaled_width = h.frame_width;
    h.frame_width = (h.upscaled_width * SUPERRES_NUM + h.superres_denom / 2) / h.superres_denom;
    Ok(())
}

/// compute_image_size (5.9.9).
fn compute_image_size(h: &mut FrameHeader) {
    h.mi_cols = 2 * ((h.frame_width as usize + 7) >> 3);
    h.mi_rows = 2 * ((h.frame_height as usize + 7) >> 3);
}

/// render_size (5.9.6).
fn render_size(r: &mut BitReader, h: &mut FrameHeader) -> Result<(), Error> {
    if r.flag()? {
        h.render_width = r.f(16)? + 1;
        h.render_height = r.f(16)? + 1;
    } else {
        h.render_width = h.upscaled_width;
        h.render_height = h.frame_height;
    }
    Ok(())
}

/// set_frame_refs (7.8): the references from LAST and GOLDEN's slots and the order hints.
fn set_frame_refs(seq: &SequenceHeader, ref_order_hint: &[u32; 8], order_hint: u32, last: usize, gold: usize) -> [usize; 7] {
    let mut idx = [-1i32; REFS_PER_FRAME];
    idx[0] = last as i32;
    idx[(GOLDEN_FRAME - LAST_FRAME) as usize] = gold as i32;
    let mut used = [false; NUM_REF_FRAMES];
    used[last] = true;
    used[gold] = true;
    let cur = 1i32 << (seq.order_hint_bits - 1);
    let shifted: [i32; 8] = std::array::from_fn(|i| cur + FrameHeader::relative_dist(seq, ref_order_hint[i], order_hint));
    // find_latest_backward
    {
        let mut r = -1i32;
        let mut latest = 0;
        for i in 0..NUM_REF_FRAMES {
            let hint = shifted[i];
            if !used[i] && hint >= cur && (r < 0 || hint >= latest) {
                r = i as i32;
                latest = hint;
            }
        }
        if r >= 0 {
            idx[(ALTREF_FRAME - LAST_FRAME) as usize] = r;
            used[r as usize] = true;
        }
    }
    // find_earliest_backward, twice: BWDREF then ALTREF2
    for rf in [BWDREF_FRAME, ALTREF2_FRAME] {
        let mut r = -1i32;
        let mut earliest = 0;
        for i in 0..NUM_REF_FRAMES {
            let hint = shifted[i];
            if !used[i] && hint >= cur && (r < 0 || hint < earliest) {
                r = i as i32;
                earliest = hint;
            }
        }
        if r >= 0 {
            idx[(rf - LAST_FRAME) as usize] = r;
            used[r as usize] = true;
        }
    }
    for rf in [LAST2_FRAME, LAST3_FRAME, BWDREF_FRAME, ALTREF2_FRAME, ALTREF_FRAME] {
        if idx[(rf - LAST_FRAME) as usize] < 0 {
            // find_latest_forward
            let mut r = -1i32;
            let mut latest = 0;
            for i in 0..NUM_REF_FRAMES {
                let hint = shifted[i];
                if !used[i] && hint < cur && (r < 0 || hint >= latest) {
                    r = i as i32;
                    latest = hint;
                }
            }
            if r >= 0 {
                idx[(rf - LAST_FRAME) as usize] = r;
                used[r as usize] = true;
            }
        }
    }
    let mut r = -1i32;
    let mut earliest = 0;
    for i in 0..NUM_REF_FRAMES {
        let hint = shifted[i];
        if r < 0 || hint < earliest {
            r = i as i32;
            earliest = hint;
        }
    }
    std::array::from_fn(|i| if idx[i] < 0 { r as usize } else { idx[i] as usize })
}

/// tile_log2 (5.9.16).
fn tile_log2(blk: u32, target: u32) -> u32 {
    let mut k = 0;
    while (blk << k) < target {
        k += 1;
    }
    k
}

/// tile_info (5.9.15).
fn tile_info(r: &mut BitReader, seq: &SequenceHeader, h: &mut FrameHeader) -> Result<(), Error> {
    let (mi_cols, mi_rows) = (h.mi_cols as u32, h.mi_rows as u32);
    let sb_cols = if seq.use_128x128_superblock { (mi_cols + 31) >> 5 } else { (mi_cols + 15) >> 4 };
    let sb_rows = if seq.use_128x128_superblock { (mi_rows + 31) >> 5 } else { (mi_rows + 15) >> 4 };
    let sb_shift = if seq.use_128x128_superblock { 5 } else { 4 };
    let sb_size = sb_shift + 2;
    let max_tile_width_sb = MAX_TILE_WIDTH >> sb_size;
    let mut max_tile_area_sb = MAX_TILE_AREA >> (2 * sb_size);
    let min_log2_tile_cols = tile_log2(max_tile_width_sb, sb_cols);
    let max_log2_tile_cols = tile_log2(1, sb_cols.min(MAX_TILE_COLS));
    let max_log2_tile_rows = tile_log2(1, sb_rows.min(MAX_TILE_ROWS));
    let min_log2_tiles = min_log2_tile_cols.max(tile_log2(max_tile_area_sb, sb_rows * sb_cols));
    h.mi_col_starts.clear();
    h.mi_row_starts.clear();
    if r.flag()? {
        // uniform_tile_spacing_flag
        h.tile_cols_log2 = min_log2_tile_cols;
        while h.tile_cols_log2 < max_log2_tile_cols {
            if r.flag()? {
                h.tile_cols_log2 += 1;
            } else {
                break;
            }
        }
        let tile_width_sb = (sb_cols + (1 << h.tile_cols_log2) - 1) >> h.tile_cols_log2;
        let mut start = 0;
        while start < sb_cols {
            h.mi_col_starts.push((start << sb_shift) as usize);
            start += tile_width_sb;
        }
        h.mi_col_starts.push(mi_cols as usize);
        h.tile_cols = h.mi_col_starts.len() - 1;
        let min_log2_tile_rows = min_log2_tiles.saturating_sub(h.tile_cols_log2);
        h.tile_rows_log2 = min_log2_tile_rows;
        while h.tile_rows_log2 < max_log2_tile_rows {
            if r.flag()? {
                h.tile_rows_log2 += 1;
            } else {
                break;
            }
        }
        let tile_height_sb = (sb_rows + (1 << h.tile_rows_log2) - 1) >> h.tile_rows_log2;
        let mut start = 0;
        while start < sb_rows {
            h.mi_row_starts.push((start << sb_shift) as usize);
            start += tile_height_sb;
        }
        h.mi_row_starts.push(mi_rows as usize);
        h.tile_rows = h.mi_row_starts.len() - 1;
    } else {
        let mut widest = 0;
        let mut start = 0;
        while start < sb_cols {
            h.mi_col_starts.push((start << sb_shift) as usize);
            let max_width = (sb_cols - start).min(max_tile_width_sb);
            let size = r.ns(max_width)? + 1;
            widest = widest.max(size);
            start += size;
            if h.mi_col_starts.len() > MAX_TILE_COLS as usize {
                return Err(Error::Bad("more than 64 AV1 tile columns"));
            }
        }
        h.mi_col_starts.push(mi_cols as usize);
        h.tile_cols = h.mi_col_starts.len() - 1;
        h.tile_cols_log2 = tile_log2(1, h.tile_cols as u32);
        max_tile_area_sb = if min_log2_tiles > 0 { (sb_rows * sb_cols) >> (min_log2_tiles + 1) } else { sb_rows * sb_cols };
        let max_tile_height_sb = (max_tile_area_sb / widest.max(1)).max(1);
        let mut start = 0;
        while start < sb_rows {
            h.mi_row_starts.push((start << sb_shift) as usize);
            let max_height = (sb_rows - start).min(max_tile_height_sb);
            start += r.ns(max_height)? + 1;
            if h.mi_row_starts.len() > MAX_TILE_ROWS as usize {
                return Err(Error::Bad("more than 64 AV1 tile rows"));
            }
        }
        h.mi_row_starts.push(mi_rows as usize);
        h.tile_rows = h.mi_row_starts.len() - 1;
        h.tile_rows_log2 = tile_log2(1, h.tile_rows as u32);
    }
    if h.tile_cols_log2 > 0 || h.tile_rows_log2 > 0 {
        h.context_update_tile_id = r.f(h.tile_rows_log2 + h.tile_cols_log2)? as usize;
        h.tile_size_bytes = r.f(2)? + 1;
        if h.context_update_tile_id >= h.tile_cols * h.tile_rows {
            return Err(Error::Bad("context_update_tile_id past the last tile"));
        }
    } else {
        h.context_update_tile_id = 0;
    }
    Ok(())
}

/// read_delta_q (5.9.13).
fn read_delta_q(r: &mut BitReader) -> Result<i32, Error> {
    if r.flag()? {
        r.su(7)
    } else {
        Ok(0)
    }
}

/// quantization_params (5.9.12).
fn quantization_params(r: &mut BitReader, seq: &SequenceHeader, h: &mut FrameHeader) -> Result<(), Error> {
    h.base_q_idx = r.f(8)? as i32;
    h.delta_q_y_dc = read_delta_q(r)?;
    if seq.num_planes > 1 {
        let diff_uv_delta = if seq.separate_uv_delta_q { r.flag()? } else { false };
        h.delta_q_u_dc = read_delta_q(r)?;
        h.delta_q_u_ac = read_delta_q(r)?;
        if diff_uv_delta {
            h.delta_q_v_dc = read_delta_q(r)?;
            h.delta_q_v_ac = read_delta_q(r)?;
        } else {
            h.delta_q_v_dc = h.delta_q_u_dc;
            h.delta_q_v_ac = h.delta_q_u_ac;
        }
    }
    h.using_qmatrix = r.flag()?;
    if h.using_qmatrix {
        h.qm_y = r.f(4)?;
        h.qm_u = r.f(4)?;
        h.qm_v = if !seq.separate_uv_delta_q { h.qm_u } else { r.f(4)? };
    }
    Ok(())
}

/// segmentation_params (5.9.14).
fn segmentation_params(r: &mut BitReader, h: &mut FrameHeader) -> Result<(), Error> {
    const BITS: [u32; 8] = [8, 6, 6, 6, 6, 3, 0, 0];
    const SIGNED: [bool; 8] = [true, true, true, true, true, false, false, false];
    const MAX: [i32; 8] = [255, MAX_LOOP_FILTER, MAX_LOOP_FILTER, MAX_LOOP_FILTER, MAX_LOOP_FILTER, 7, 0, 0];
    h.segmentation_enabled = r.flag()?;
    if h.segmentation_enabled {
        if h.primary_ref_frame == PRIMARY_REF_NONE {
            h.segmentation_update_map = true;
            h.segmentation_temporal_update = false;
            h.segmentation_update_data = true;
        } else {
            h.segmentation_update_map = r.flag()?;
            if h.segmentation_update_map {
                h.segmentation_temporal_update = r.flag()?;
            }
            h.segmentation_update_data = r.flag()?;
        }
        if h.segmentation_update_data {
            for i in 0..MAX_SEGMENTS {
                for j in 0..SEG_LVL_MAX {
                    let enabled = r.flag()?;
                    h.feature_enabled[i][j] = enabled;
                    let mut clipped = 0;
                    if enabled {
                        let bits = BITS[j];
                        let limit = MAX[j];
                        if SIGNED[j] {
                            clipped = r.su(1 + bits)?.clamp(-limit, limit);
                        } else {
                            clipped = (r.f(bits)? as i32).clamp(0, limit);
                        }
                    }
                    h.feature_data[i][j] = clipped;
                }
            }
        }
    } else {
        h.feature_enabled = [[false; 8]; 8];
        h.feature_data = [[0; 8]; 8];
    }
    h.seg_id_pre_skip = false;
    h.last_active_seg_id = 0;
    for i in 0..MAX_SEGMENTS {
        for j in 0..SEG_LVL_MAX {
            if h.feature_enabled[i][j] {
                h.last_active_seg_id = i;
                if j >= SEG_LVL_REF_FRAME {
                    h.seg_id_pre_skip = true;
                }
            }
        }
    }
    Ok(())
}

/// loop_filter_params (5.9.11).
fn loop_filter_params(r: &mut BitReader, seq: &SequenceHeader, h: &mut FrameHeader) -> Result<(), Error> {
    if h.coded_lossless || h.allow_intrabc {
        h.loop_filter_level[0] = 0;
        h.loop_filter_level[1] = 0;
        h.loop_filter_ref_deltas = DEFAULT_LF_REF_DELTAS;
        h.loop_filter_mode_deltas = [0; 2];
        return Ok(());
    }
    h.loop_filter_level[0] = r.f(6)? as i32;
    h.loop_filter_level[1] = r.f(6)? as i32;
    if seq.num_planes > 1 && (h.loop_filter_level[0] != 0 || h.loop_filter_level[1] != 0) {
        h.loop_filter_level[2] = r.f(6)? as i32;
        h.loop_filter_level[3] = r.f(6)? as i32;
    }
    h.loop_filter_sharpness = r.f(3)? as i32;
    h.loop_filter_delta_enabled = r.flag()?;
    if h.loop_filter_delta_enabled && r.flag()? {
        // loop_filter_delta_update
        for i in 0..TOTAL_REFS_PER_FRAME {
            if r.flag()? {
                h.loop_filter_ref_deltas[i] = r.su(7)?;
            }
        }
        for i in 0..2 {
            if r.flag()? {
                h.loop_filter_mode_deltas[i] = r.su(7)?;
            }
        }
    }
    Ok(())
}

/// cdef_params (5.9.19).
fn cdef_params(r: &mut BitReader, seq: &SequenceHeader, h: &mut FrameHeader) -> Result<(), Error> {
    if h.coded_lossless || h.allow_intrabc || !seq.enable_cdef {
        h.cdef_bits = 0;
        h.cdef_y_pri_strength[0] = 0;
        h.cdef_y_sec_strength[0] = 0;
        h.cdef_uv_pri_strength[0] = 0;
        h.cdef_uv_sec_strength[0] = 0;
        h.cdef_damping = 3;
        return Ok(());
    }
    h.cdef_damping = r.f(2)? as i32 + 3;
    h.cdef_bits = r.f(2)?;
    for i in 0..(1usize << h.cdef_bits) {
        h.cdef_y_pri_strength[i] = r.f(4)? as i32;
        h.cdef_y_sec_strength[i] = r.f(2)? as i32;
        if h.cdef_y_sec_strength[i] == 3 {
            h.cdef_y_sec_strength[i] += 1;
        }
        if seq.num_planes > 1 {
            h.cdef_uv_pri_strength[i] = r.f(4)? as i32;
            h.cdef_uv_sec_strength[i] = r.f(2)? as i32;
            if h.cdef_uv_sec_strength[i] == 3 {
                h.cdef_uv_sec_strength[i] += 1;
            }
        }
    }
    Ok(())
}

/// lr_params (5.9.20).
fn lr_params(r: &mut BitReader, seq: &SequenceHeader, h: &mut FrameHeader) -> Result<(), Error> {
    h.frame_restoration_type = [RESTORE_NONE; 3];
    h.uses_lr = false;
    if h.all_lossless || h.allow_intrabc || !seq.enable_restoration {
        return Ok(());
    }
    let mut uses_chroma_lr = false;
    for i in 0..seq.num_planes {
        let t = REMAP_LR_TYPE[r.f(2)? as usize];
        h.frame_restoration_type[i] = t;
        if t != RESTORE_NONE {
            h.uses_lr = true;
            if i > 0 {
                uses_chroma_lr = true;
            }
        }
    }
    if h.uses_lr {
        let mut shift;
        if seq.use_128x128_superblock {
            shift = r.f(1)?;
            shift += 1;
        } else {
            shift = r.f(1)?;
            if shift != 0 {
                shift += r.f(1)?;
            }
        }
        h.loop_restoration_size[0] = RESTORATION_TILESIZE_MAX >> (2 - shift);
        let uv_shift = if seq.subsampling_x && seq.subsampling_y && uses_chroma_lr { r.f(1)? } else { 0 };
        h.loop_restoration_size[1] = h.loop_restoration_size[0] >> uv_shift;
        h.loop_restoration_size[2] = h.loop_restoration_size[0] >> uv_shift;
    }
    Ok(())
}

/// skip_mode_params (5.9.22).
fn skip_mode_params(r: &mut BitReader, seq: &SequenceHeader, h: &mut FrameHeader, ref_order_hint: &[u32; 8]) -> Result<(), Error> {
    let mut allowed = false;
    if !(h.frame_is_intra || !h.reference_select || !seq.enable_order_hint) {
        let dist = |a: u32, b: u32| FrameHeader::relative_dist(seq, a, b);
        let mut forward_idx = -1i32;
        let mut backward_idx = -1i32;
        let mut forward_hint = 0;
        let mut backward_hint = 0;
        for i in 0..REFS_PER_FRAME {
            let ref_hint = ref_order_hint[h.ref_frame_idx[i]];
            if dist(ref_hint, h.order_hint) < 0 {
                if forward_idx < 0 || dist(ref_hint, forward_hint) > 0 {
                    forward_idx = i as i32;
                    forward_hint = ref_hint;
                }
            } else if dist(ref_hint, h.order_hint) > 0 && (backward_idx < 0 || dist(ref_hint, backward_hint) < 0) {
                backward_idx = i as i32;
                backward_hint = ref_hint;
            }
        }
        if forward_idx < 0 {
            allowed = false;
        } else if backward_idx >= 0 {
            allowed = true;
            h.skip_mode_frame = [LAST_FRAME + forward_idx.min(backward_idx) as i8, LAST_FRAME + forward_idx.max(backward_idx) as i8];
        } else {
            let mut second_idx = -1i32;
            let mut second_hint = 0;
            for i in 0..REFS_PER_FRAME {
                let ref_hint = ref_order_hint[h.ref_frame_idx[i]];
                if dist(ref_hint, forward_hint) < 0 && (second_idx < 0 || dist(ref_hint, second_hint) > 0) {
                    second_idx = i as i32;
                    second_hint = ref_hint;
                }
            }
            if second_idx >= 0 {
                allowed = true;
                h.skip_mode_frame = [LAST_FRAME + forward_idx.min(second_idx) as i8, LAST_FRAME + forward_idx.max(second_idx) as i8];
            }
        }
    }
    h.skip_mode_present = if allowed { r.flag()? } else { false };
    Ok(())
}

/// global_motion_params (5.9.24).
fn global_motion_params(r: &mut BitReader, h: &mut FrameHeader) -> Result<(), Error> {
    h.gm_type = [IDENTITY; 8];
    h.gm_params = [DEFAULT_GM; 8];
    if h.frame_is_intra {
        return Ok(());
    }
    for rf in LAST_FRAME as usize..=ALTREF_FRAME as usize {
        let typ = if r.flag()? {
            if r.flag()? {
                ROTZOOM
            } else if r.flag()? {
                TRANSLATION
            } else {
                AFFINE
            }
        } else {
            IDENTITY
        };
        h.gm_type[rf] = typ;
        if typ >= ROTZOOM {
            read_global_param(r, h, typ, rf, 2)?;
            read_global_param(r, h, typ, rf, 3)?;
            if typ == AFFINE {
                read_global_param(r, h, typ, rf, 4)?;
                read_global_param(r, h, typ, rf, 5)?;
            } else {
                h.gm_params[rf][4] = -h.gm_params[rf][3];
                h.gm_params[rf][5] = h.gm_params[rf][2];
            }
        }
        if typ >= TRANSLATION {
            read_global_param(r, h, typ, rf, 0)?;
            read_global_param(r, h, typ, rf, 1)?;
        }
    }
    Ok(())
}

/// read_global_param (5.9.25).
fn read_global_param(r: &mut BitReader, h: &mut FrameHeader, typ: u8, rf: usize, idx: usize) -> Result<(), Error> {
    let mut abs_bits = GM_ABS_ALPHA_BITS;
    let mut prec_bits = GM_ALPHA_PREC_BITS;
    if idx < 2 {
        if typ == TRANSLATION {
            let hp = !h.allow_high_precision_mv as u32;
            abs_bits = GM_ABS_TRANS_ONLY_BITS - hp;
            prec_bits = GM_TRANS_ONLY_PREC_BITS - hp;
        } else {
            abs_bits = GM_ABS_TRANS_BITS;
            prec_bits = GM_TRANS_PREC_BITS;
        }
    }
    let prec_diff = WARPEDMODEL_PREC_BITS - prec_bits;
    let round = if idx % 3 == 2 { 1 << WARPEDMODEL_PREC_BITS } else { 0 };
    let sub = if idx % 3 == 2 { 1 << prec_bits } else { 0 };
    let mx = 1i32 << abs_bits;
    let rr = (h.prev_gm_params[rf][idx] >> prec_diff) - sub;
    h.gm_params[rf][idx] = (decode_signed_subexp_with_ref(r, -mx, mx + 1, rr)? << prec_diff) + round;
    Ok(())
}

/// decode_signed_subexp_with_ref (5.9.26).
fn decode_signed_subexp_with_ref(r: &mut BitReader, low: i32, high: i32, rr: i32) -> Result<i32, Error> {
    let x = decode_unsigned_subexp_with_ref(r, high - low, rr - low)?;
    Ok(x + low)
}

/// decode_unsigned_subexp_with_ref (5.9.27).
fn decode_unsigned_subexp_with_ref(r: &mut BitReader, mx: i32, rr: i32) -> Result<i32, Error> {
    let v = decode_subexp(r, mx)?;
    Ok(if (rr << 1) <= mx { inverse_recenter(rr, v) } else { mx - 1 - inverse_recenter(mx - 1 - rr, v) })
}

/// decode_subexp (5.9.28).
fn decode_subexp(r: &mut BitReader, num_syms: i32) -> Result<i32, Error> {
    let mut i = 0;
    let mut mk = 0;
    let k = 3;
    loop {
        let b2 = if i != 0 { k + i - 1 } else { k };
        let a = 1 << b2;
        if num_syms <= mk + 3 * a {
            return Ok(r.ns((num_syms - mk) as u32)? as i32 + mk);
        }
        if r.flag()? {
            i += 1;
            mk += a;
        } else {
            return Ok(r.f(b2 as u32)? as i32 + mk);
        }
    }
}

/// inverse_recenter (5.9.29).
pub fn inverse_recenter(r: i32, v: i32) -> i32 {
    if v > 2 * r {
        v
    } else if v & 1 != 0 {
        r - ((v + 1) >> 1)
    } else {
        r + (v >> 1)
    }
}

/// film_grain_params (5.9.30).
fn film_grain_params(r: &mut BitReader, seq: &SequenceHeader, refs: &[RefInfo; 8], h: &mut FrameHeader) -> Result<(), Error> {
    if !seq.film_grain_params_present || (!h.show_frame && !h.showable_frame) {
        h.film_grain = FilmGrain::default();
        return Ok(());
    }
    let mut g = FilmGrain { apply_grain: r.flag()?, ..Default::default() };
    if !g.apply_grain {
        h.film_grain = FilmGrain::default();
        return Ok(());
    }
    g.grain_seed = r.f(16)?;
    g.update_grain = if h.frame_type == INTER_FRAME { r.flag()? } else { true };
    if !g.update_grain {
        let idx = r.f(3)? as usize;
        let seed = g.grain_seed;
        // load_grain_params: every field from the reference, but the seed just read
        g = refs[idx].grain.clone();
        g.grain_seed = seed;
        h.film_grain = g;
        return Ok(());
    }
    g.num_y_points = r.f(4)? as usize;
    if g.num_y_points > 14 {
        return Err(Error::Bad("more than 14 film grain luma points"));
    }
    for i in 0..g.num_y_points {
        g.point_y_value[i] = r.f(8)? as u8;
        g.point_y_scaling[i] = r.f(8)? as u8;
    }
    g.chroma_scaling_from_luma = if seq.mono_chrome { false } else { r.flag()? };
    if seq.mono_chrome || g.chroma_scaling_from_luma || (seq.subsampling_x && seq.subsampling_y && g.num_y_points == 0) {
        g.num_cb_points = 0;
        g.num_cr_points = 0;
    } else {
        g.num_cb_points = r.f(4)? as usize;
        if g.num_cb_points > 10 {
            return Err(Error::Bad("more than 10 film grain cb points"));
        }
        for i in 0..g.num_cb_points {
            g.point_cb_value[i] = r.f(8)? as u8;
            g.point_cb_scaling[i] = r.f(8)? as u8;
        }
        g.num_cr_points = r.f(4)? as usize;
        if g.num_cr_points > 10 {
            return Err(Error::Bad("more than 10 film grain cr points"));
        }
        for i in 0..g.num_cr_points {
            g.point_cr_value[i] = r.f(8)? as u8;
            g.point_cr_scaling[i] = r.f(8)? as u8;
        }
    }
    g.grain_scaling_minus_8 = r.f(2)?;
    g.ar_coeff_lag = r.f(2)?;
    let num_pos_luma = (2 * g.ar_coeff_lag * (g.ar_coeff_lag + 1)) as usize;
    let num_pos_chroma;
    if g.num_y_points > 0 {
        num_pos_chroma = num_pos_luma + 1;
        for i in 0..num_pos_luma {
            g.ar_coeffs_y_plus_128[i] = r.f(8)? as u8;
        }
    } else {
        num_pos_chroma = num_pos_luma;
    }
    if g.chroma_scaling_from_luma || g.num_cb_points > 0 {
        for i in 0..num_pos_chroma {
            g.ar_coeffs_cb_plus_128[i] = r.f(8)? as u8;
        }
    }
    if g.chroma_scaling_from_luma || g.num_cr_points > 0 {
        for i in 0..num_pos_chroma {
            g.ar_coeffs_cr_plus_128[i] = r.f(8)? as u8;
        }
    }
    g.ar_coeff_shift_minus_6 = r.f(2)?;
    g.grain_scale_shift = r.f(2)?;
    if g.num_cb_points > 0 {
        g.cb_mult = r.f(8)?;
        g.cb_luma_mult = r.f(8)?;
        g.cb_offset = r.f(9)?;
    }
    if g.num_cr_points > 0 {
        g.cr_mult = r.f(8)?;
        g.cr_luma_mult = r.f(8)?;
        g.cr_offset = r.f(9)?;
    }
    g.overlap_flag = r.flag()?;
    g.clip_to_restricted_range = r.flag()?;
    h.film_grain = g;
    Ok(())
}

/// The tile group header (5.11.1): tg_start and tg_end, and where the tiles begin.
pub fn tile_group_header(h: &FrameHeader, data: &[u8]) -> Result<(usize, usize, usize), Error> {
    let num_tiles = h.tile_cols * h.tile_rows;
    let mut r = BitReader::new(data);
    let mut start = 0;
    let mut end = num_tiles - 1;
    if num_tiles > 1 && r.flag()? {
        let bits = h.tile_cols_log2 + h.tile_rows_log2;
        start = r.f(bits)? as usize;
        end = r.f(bits)? as usize;
    }
    r.byte_align();
    if end >= num_tiles || start > end {
        return Err(Error::Bad("a tile group outside the frame's tiles"));
    }
    Ok((start, end, r.byte_pos()))
}

/// The unused-table warning is kept quiet here: Block sizes used by the header's callers.
pub fn mi_width_log2(b: usize) -> u32 {
    MI_WIDTH_LOG2[b] as u32
}
