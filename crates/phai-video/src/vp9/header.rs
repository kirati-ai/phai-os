//! The frame headers (spec 6.1-6.3, semantics 7.2-7.3): the uncompressed header read bit by bit,
//! and the compressed header read with the boolean decoder (transform mode, reference mode and the
//! probability updates).

use super::bits::{BitReader, BoolDecoder};
use super::probs::{self, FrameContext};
use super::Error;

pub const KEY_FRAME: u8 = 0;

pub const INTRA_FRAME: i8 = 0;
pub const LAST_FRAME: i8 = 1;
pub const GOLDEN_FRAME: i8 = 2;
pub const ALTREF_FRAME: i8 = 3;
/// No second reference.
pub const NONE_FRAME: i8 = -1;

pub const SWITCHABLE: u8 = 4;
/// Filters by their number here: REGULAR (EIGHTTAP), SMOOTH, SHARP, BILINEAR.
pub const LITERAL_TO_FILTER: [u8; 4] = [1, 0, 2, 3];

pub const ONLY_4X4: u8 = 0;
pub const ALLOW_32X32: u8 = 3;
pub const TX_MODE_SELECT: u8 = 4;

pub const SINGLE_REFERENCE: u8 = 0;
pub const COMPOUND_REFERENCE: u8 = 1;
pub const REFERENCE_MODE_SELECT: u8 = 2;

pub const SEG_LVL_ALT_Q: usize = 0;
pub const SEG_LVL_ALT_L: usize = 1;
pub const SEG_LVL_REF_FRAME: usize = 2;
pub const SEG_LVL_SKIP: usize = 3;
const SEG_FEATURE_BITS: [u32; 4] = [8, 6, 2, 0];
const SEG_FEATURE_SIGNED: [bool; 4] = [true, true, false, false];
const SEG_FEATURE_MAX: [i32; 4] = [255, 63, 3, 0];

/// The loop filter's settings that live from frame to frame (spec 7.2: the deltas keep their
/// values until changed).
#[derive(Clone, Debug)]
pub struct LoopFilter {
    pub level: u8,
    pub sharpness: u8,
    pub delta_enabled: bool,
    pub ref_deltas: [i8; 4],
    pub mode_deltas: [i8; 2],
}

impl Default for LoopFilter {
    fn default() -> Self {
        LoopFilter { level: 0, sharpness: 0, delta_enabled: true, ref_deltas: [1, 0, -1, -1], mode_deltas: [0, 0] }
    }
}

/// Segmentation (spec 6.2.11, 7.2.10), which also lives from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct Segmentation {
    pub enabled: bool,
    pub update_map: bool,
    pub temporal_update: bool,
    pub tree_probs: [u8; 7],
    pub pred_probs: [u8; 3],
    pub abs_delta: bool,
    pub feature_enabled: [[bool; 4]; 8],
    pub feature_data: [[i32; 4]; 8],
}

impl Segmentation {
    pub fn active(&self, seg: usize, feature: usize) -> bool {
        self.enabled && self.feature_enabled[seg & 7][feature]
    }
    pub fn data(&self, seg: usize, feature: usize) -> i32 {
        self.feature_data[seg & 7][feature]
    }
}

/// What lives between frames and the header reads or resets.
#[derive(Clone, Debug, Default)]
pub struct Persistent {
    pub lf: LoopFilter,
    pub seg: Segmentation,
}

/// The size of each reference slot, for frame_size_with_refs (spec 6.2.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefInfo {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub ss_x: bool,
    pub ss_y: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Header {
    pub profile: u8,
    pub show_existing_frame: bool,
    pub frame_to_show: usize,
    pub frame_type: u8,
    pub show_frame: bool,
    pub error_resilient: bool,
    pub intra_only: bool,
    pub reset_frame_context: u8,
    pub bit_depth: u8,
    pub color_space: u8,
    pub color_range: bool,
    pub ss_x: bool,
    pub ss_y: bool,
    pub refresh_frame_flags: u8,
    pub ref_frame_idx: [usize; 3],
    /// By reference frame: [intra, last, golden, altref].
    pub sign_bias: [bool; 4],
    pub width: u32,
    pub height: u32,
    pub render_width: u32,
    pub render_height: u32,
    pub allow_hp: bool,
    pub interp_filter: u8,
    pub refresh_frame_context: bool,
    pub frame_parallel: bool,
    pub frame_context_idx: usize,
    pub base_q_idx: i32,
    pub delta_q_y_dc: i32,
    pub delta_q_uv_dc: i32,
    pub delta_q_uv_ac: i32,
    pub lossless: bool,
    pub tile_cols_log2: u32,
    pub tile_rows_log2: u32,
    pub header_size: usize,
    /// Bytes the uncompressed header took.
    pub uncompressed_size: usize,
    // from the compressed header
    pub tx_mode: u8,
    pub reference_mode: u8,
    pub comp_fixed_ref: i8,
    pub comp_var_ref: [i8; 2],
    /// Whether setup_past_independence ran (the caller resets its probability slots).
    pub reset_contexts: bool,
}

impl Header {
    pub fn is_intra(&self) -> bool {
        self.frame_type == KEY_FRAME || self.intra_only
    }
    pub fn mi_cols(&self) -> usize {
        (self.width as usize).div_ceil(8)
    }
    pub fn mi_rows(&self) -> usize {
        (self.height as usize).div_ceil(8)
    }
    pub fn sb64_cols(&self) -> usize {
        self.mi_cols().div_ceil(8)
    }
    pub fn sb64_rows(&self) -> usize {
        self.mi_rows().div_ceil(8)
    }
}

const BAD: Error = Error::Bad("uncompressed header cut short");

fn sync_code(r: &mut BitReader) -> Result<(), Error> {
    if r.f(8).ok_or(BAD)? != 0x49 || r.f(8).ok_or(BAD)? != 0x83 || r.f(8).ok_or(BAD)? != 0x42 {
        return Err(Error::Bad("frame sync code wrong"));
    }
    Ok(())
}

fn color_config(r: &mut BitReader, h: &mut Header) -> Result<(), Error> {
    h.bit_depth = if h.profile >= 2 { if r.f(1).ok_or(BAD)? == 1 { 12 } else { 10 } } else { 8 };
    h.color_space = r.f(3).ok_or(BAD)? as u8;
    if h.color_space != 7 {
        h.color_range = r.f(1).ok_or(BAD)? == 1;
        if h.profile == 1 || h.profile == 3 {
            h.ss_x = r.f(1).ok_or(BAD)? == 1;
            h.ss_y = r.f(1).ok_or(BAD)? == 1;
            if r.f(1).ok_or(BAD)? != 0 {
                return Err(Error::Bad("reserved bit set"));
            }
            if h.ss_x && h.ss_y {
                return Err(Error::Bad("4:2:0 is profile 0 or 2"));
            }
        } else {
            h.ss_x = true;
            h.ss_y = true;
        }
    } else {
        h.color_range = true;
        if h.profile == 1 || h.profile == 3 {
            h.ss_x = false;
            h.ss_y = false;
            if r.f(1).ok_or(BAD)? != 0 {
                return Err(Error::Bad("reserved bit set"));
            }
        } else {
            return Err(Error::Bad("RGB needs profile 1 or 3"));
        }
    }
    Ok(())
}

fn frame_size(r: &mut BitReader, h: &mut Header) -> Result<(), Error> {
    h.width = r.f(16).ok_or(BAD)? + 1;
    h.height = r.f(16).ok_or(BAD)? + 1;
    Ok(())
}

fn render_size(r: &mut BitReader, h: &mut Header) -> Result<(), Error> {
    if r.f(1).ok_or(BAD)? == 1 {
        h.render_width = r.f(16).ok_or(BAD)? + 1;
        h.render_height = r.f(16).ok_or(BAD)? + 1;
    } else {
        h.render_width = h.width;
        h.render_height = h.height;
    }
    Ok(())
}

fn delta_q(r: &mut BitReader) -> Result<i32, Error> {
    Ok(if r.f(1).ok_or(BAD)? == 1 { r.su(4).ok_or(BAD)? } else { 0 })
}

/// Whether a reference of ref_w x ref_h can predict a frame of w x h (spec 7.2: at most twice as
/// large, at least a sixteenth).
pub fn scalable(ref_w: u32, ref_h: u32, w: u32, h: u32) -> bool {
    2 * w as u64 >= ref_w as u64 && 2 * h as u64 >= ref_h as u64 && w as u64 <= 16 * ref_w as u64 && h as u64 <= 16 * ref_h as u64
}

/// setup_past_independence's part on what lives between frames (the probabilities are the
/// caller's).
pub fn reset_persistent(p: &mut Persistent) {
    p.seg.feature_enabled = [[false; 4]; 8];
    p.seg.feature_data = [[0; 4]; 8];
    p.seg.abs_delta = false;
    p.lf.delta_enabled = true;
    p.lf.ref_deltas = [1, 0, -1, -1];
    p.lf.mode_deltas = [0, 0];
}

/// The uncompressed header (spec 6.2). `refs` gives each slot's size and format (None: empty).
pub fn uncompressed(data: &[u8], p: &mut Persistent, refs: &[Option<RefInfo>; 8], last: Option<&Header>) -> Result<Header, Error> {
    let mut r = BitReader::new(data);
    let mut h = Header::default();
    if r.f(2).ok_or(BAD)? != 2 {
        return Err(Error::Bad("not a VP9 frame (frame marker)"));
    }
    let lo = r.f(1).ok_or(BAD)?;
    let hi = r.f(1).ok_or(BAD)?;
    h.profile = (hi << 1 | lo) as u8;
    if h.profile == 3 && r.f(1).ok_or(BAD)? != 0 {
        return Err(Error::Bad("reserved bit set"));
    }
    h.show_existing_frame = r.f(1).ok_or(BAD)? == 1;
    if h.show_existing_frame {
        h.frame_to_show = r.f(3).ok_or(BAD)? as usize;
        h.uncompressed_size = r.bytes_used();
        return Ok(h);
    }
    h.frame_type = r.f(1).ok_or(BAD)? as u8;
    h.show_frame = r.f(1).ok_or(BAD)? == 1;
    h.error_resilient = r.f(1).ok_or(BAD)? == 1;
    if h.frame_type == KEY_FRAME {
        sync_code(&mut r)?;
        color_config(&mut r, &mut h)?;
        frame_size(&mut r, &mut h)?;
        render_size(&mut r, &mut h)?;
        h.refresh_frame_flags = 0xFF;
    } else {
        h.intra_only = if h.show_frame { false } else { r.f(1).ok_or(BAD)? == 1 };
        h.reset_frame_context = if h.error_resilient { 0 } else { r.f(2).ok_or(BAD)? as u8 };
        if h.intra_only {
            sync_code(&mut r)?;
            if h.profile > 0 {
                color_config(&mut r, &mut h)?;
            } else {
                h.color_space = 2; // CS_BT_601
                h.ss_x = true;
                h.ss_y = true;
                h.bit_depth = 8;
            }
            h.refresh_frame_flags = r.f(8).ok_or(BAD)? as u8;
            frame_size(&mut r, &mut h)?;
            render_size(&mut r, &mut h)?;
        } else {
            h.refresh_frame_flags = r.f(8).ok_or(BAD)? as u8;
            for i in 0..3 {
                h.ref_frame_idx[i] = r.f(3).ok_or(BAD)? as usize;
                h.sign_bias[1 + i] = r.f(1).ok_or(BAD)? == 1;
            }
            // frame_size_with_refs
            let mut found = false;
            for i in 0..3 {
                if r.f(1).ok_or(BAD)? == 1 {
                    let info = refs[h.ref_frame_idx[i]].ok_or(Error::Bad("a reference frame is missing"))?;
                    h.width = info.width;
                    h.height = info.height;
                    found = true;
                    break;
                }
            }
            if !found {
                frame_size(&mut r, &mut h)?;
            }
            render_size(&mut r, &mut h)?;
            h.allow_hp = r.f(1).ok_or(BAD)? == 1;
            h.interp_filter = if r.f(1).ok_or(BAD)? == 1 { SWITCHABLE } else { LITERAL_TO_FILTER[r.f(2).ok_or(BAD)? as usize] };
            // an inter frame takes its format from its references (they must all agree)
            let first = refs[h.ref_frame_idx[0]].ok_or(Error::Bad("a reference frame is missing"))?;
            h.bit_depth = first.bit_depth;
            h.ss_x = first.ss_x;
            h.ss_y = first.ss_y;
            if let Some(l) = last {
                h.color_space = l.color_space;
                h.color_range = l.color_range;
            }
            let mut any_usable = false;
            for i in 0..3 {
                let info = refs[h.ref_frame_idx[i]].ok_or(Error::Bad("a reference frame is missing"))?;
                if info.bit_depth != h.bit_depth || info.ss_x != h.ss_x || info.ss_y != h.ss_y {
                    return Err(Error::Bad("references of different formats"));
                }
                // spec 7.2: 2 * FrameWidth >= RefFrameWidth, FrameWidth <= 16 * RefFrameWidth (and
                // heights); a reference outside it is refused where a block uses it
                any_usable |= scalable(info.width, info.height, h.width, h.height);
            }
            if !any_usable {
                return Err(Error::Bad("no reference frame of a size that can be scaled"));
            }
        }
    }
    if h.profile < 2 && h.bit_depth != 8 || h.profile >= 2 && h.bit_depth == 8 {
        return Err(Error::Bad("bit depth does not match the profile"));
    }
    if h.error_resilient {
        h.refresh_frame_context = false;
        h.frame_parallel = true;
    } else {
        h.refresh_frame_context = r.f(1).ok_or(BAD)? == 1;
        h.frame_parallel = r.f(1).ok_or(BAD)? == 1;
    }
    h.frame_context_idx = r.f(2).ok_or(BAD)? as usize;
    if h.is_intra() || h.error_resilient {
        reset_persistent(p);
        h.reset_contexts = true;
    }
    // loop_filter_params
    p.lf.level = r.f(6).ok_or(BAD)? as u8;
    p.lf.sharpness = r.f(3).ok_or(BAD)? as u8;
    p.lf.delta_enabled = r.f(1).ok_or(BAD)? == 1;
    if p.lf.delta_enabled && r.f(1).ok_or(BAD)? == 1 {
        for i in 0..4 {
            if r.f(1).ok_or(BAD)? == 1 {
                p.lf.ref_deltas[i] = r.su(6).ok_or(BAD)? as i8;
            }
        }
        for i in 0..2 {
            if r.f(1).ok_or(BAD)? == 1 {
                p.lf.mode_deltas[i] = r.su(6).ok_or(BAD)? as i8;
            }
        }
    }
    // quantization_params
    h.base_q_idx = r.f(8).ok_or(BAD)? as i32;
    h.delta_q_y_dc = delta_q(&mut r)?;
    h.delta_q_uv_dc = delta_q(&mut r)?;
    h.delta_q_uv_ac = delta_q(&mut r)?;
    h.lossless = h.base_q_idx == 0 && h.delta_q_y_dc == 0 && h.delta_q_uv_dc == 0 && h.delta_q_uv_ac == 0;
    // segmentation_params
    let s = &mut p.seg;
    s.update_map = false;
    s.enabled = r.f(1).ok_or(BAD)? == 1;
    if s.enabled {
        s.update_map = r.f(1).ok_or(BAD)? == 1;
        if s.update_map {
            for i in 0..7 {
                s.tree_probs[i] = if r.f(1).ok_or(BAD)? == 1 { r.f(8).ok_or(BAD)? as u8 } else { 255 };
            }
            s.temporal_update = r.f(1).ok_or(BAD)? == 1;
            for i in 0..3 {
                s.pred_probs[i] = if s.temporal_update && r.f(1).ok_or(BAD)? == 1 { r.f(8).ok_or(BAD)? as u8 } else { 255 };
            }
        }
        if r.f(1).ok_or(BAD)? == 1 {
            s.abs_delta = r.f(1).ok_or(BAD)? == 1;
            for i in 0..8 {
                for j in 0..4 {
                    let enabled = r.f(1).ok_or(BAD)? == 1;
                    let mut v = 0i32;
                    if enabled {
                        v = (r.f(SEG_FEATURE_BITS[j]).ok_or(BAD)? as i32).min(SEG_FEATURE_MAX[j]);
                        if SEG_FEATURE_SIGNED[j] && r.f(1).ok_or(BAD)? == 1 {
                            v = -v;
                        }
                    }
                    s.feature_enabled[i][j] = enabled;
                    s.feature_data[i][j] = v;
                }
            }
        }
    }
    // tile_info
    let sb_cols = h.sb64_cols() as u32;
    let mut min_log2 = 0;
    while (64u32 << min_log2) < sb_cols {
        min_log2 += 1;
    }
    let mut max_log2 = 1;
    while (sb_cols >> max_log2) >= 4 {
        max_log2 += 1;
    }
    let max_log2 = max_log2 - 1;
    h.tile_cols_log2 = min_log2;
    while h.tile_cols_log2 < max_log2 {
        if r.f(1).ok_or(BAD)? == 1 {
            h.tile_cols_log2 += 1;
        } else {
            break;
        }
    }
    h.tile_rows_log2 = r.f(1).ok_or(BAD)?;
    if h.tile_rows_log2 == 1 {
        h.tile_rows_log2 += r.f(1).ok_or(BAD)?;
    }
    h.header_size = r.f(16).ok_or(BAD)? as usize;
    h.uncompressed_size = r.bytes_used();
    if h.header_size == 0 {
        return Err(Error::Bad("no compressed header"));
    }
    Ok(h)
}

// ---- the compressed header (spec 6.3) ----

fn diff_update(bd: &mut BoolDecoder, p: &mut u8) {
    if bd.read(252) {
        let delta = decode_term_subexp(bd);
        *p = probs::inv_remap_prob(delta, *p);
    }
}

fn decode_term_subexp(bd: &mut BoolDecoder) -> u32 {
    if bd.literal(1) == 0 {
        return bd.literal(4);
    }
    if bd.literal(1) == 0 {
        return bd.literal(4) + 16;
    }
    if bd.literal(1) == 0 {
        return bd.literal(5) + 32;
    }
    let v = bd.literal(7);
    if v < 65 {
        return v + 64;
    }
    let bit = bd.literal(1);
    (v << 1) - 1 + bit
}

fn update_mv_prob(bd: &mut BoolDecoder, p: &mut u8) {
    if bd.read(252) {
        *p = ((bd.literal(7) << 1) | 1) as u8;
    }
}

/// The compressed header: reads into `h` (tx_mode, reference_mode) and updates `fc`.
pub fn compressed(data: &[u8], h: &mut Header, fc: &mut FrameContext) -> Result<(), Error> {
    let mut bd = BoolDecoder::new(data).ok_or(Error::Bad("compressed header's marker bit set"))?;
    // read_tx_mode
    h.tx_mode = if h.lossless {
        ONLY_4X4
    } else {
        let mut m = bd.literal(2) as u8;
        if m == ALLOW_32X32 {
            m += bd.literal(1) as u8;
        }
        m
    };
    if h.tx_mode == TX_MODE_SELECT {
        for i in 0..2 {
            diff_update(&mut bd, &mut fc.tx8[i][0]);
        }
        for i in 0..2 {
            for j in 0..2 {
                diff_update(&mut bd, &mut fc.tx16[i][j]);
            }
        }
        for i in 0..2 {
            for j in 0..3 {
                diff_update(&mut bd, &mut fc.tx32[i][j]);
            }
        }
    }
    // read_coef_probs
    let max_tx = [0usize, 1, 2, 3, 3][h.tx_mode as usize];
    for tx in 0..=max_tx {
        if bd.literal(1) == 1 {
            for i in 0..2 {
                for j in 0..2 {
                    for k in 0..6 {
                        let n = if k == 0 { 3 } else { 6 };
                        for l in 0..n {
                            for m in 0..3 {
                                diff_update(&mut bd, &mut fc.coef[tx][i][j][k][l][m]);
                            }
                        }
                    }
                }
            }
        }
    }
    for i in 0..3 {
        diff_update(&mut bd, &mut fc.skip[i]);
    }
    if !h.is_intra() {
        for i in 0..7 {
            for j in 0..3 {
                diff_update(&mut bd, &mut fc.inter_mode[i][j]);
            }
        }
        if h.interp_filter == SWITCHABLE {
            for i in 0..4 {
                for j in 0..2 {
                    diff_update(&mut bd, &mut fc.interp_filter[i][j]);
                }
            }
        }
        for i in 0..4 {
            diff_update(&mut bd, &mut fc.is_inter[i]);
        }
        // frame_reference_mode
        let compound_allowed = (1..3).any(|i| h.sign_bias[i + 1] != h.sign_bias[1]);
        h.reference_mode = if compound_allowed {
            if bd.literal(1) == 1 {
                if bd.literal(1) == 1 {
                    REFERENCE_MODE_SELECT
                } else {
                    COMPOUND_REFERENCE
                }
            } else {
                SINGLE_REFERENCE
            }
        } else {
            SINGLE_REFERENCE
        };
        // setup_compound_reference_mode
        let sb = &h.sign_bias;
        if sb[1] == sb[2] {
            h.comp_fixed_ref = ALTREF_FRAME;
            h.comp_var_ref = [LAST_FRAME, GOLDEN_FRAME];
        } else if sb[1] == sb[3] {
            h.comp_fixed_ref = GOLDEN_FRAME;
            h.comp_var_ref = [LAST_FRAME, ALTREF_FRAME];
        } else {
            h.comp_fixed_ref = LAST_FRAME;
            h.comp_var_ref = [GOLDEN_FRAME, ALTREF_FRAME];
        }
        // frame_reference_mode_probs
        if h.reference_mode == REFERENCE_MODE_SELECT {
            for i in 0..5 {
                diff_update(&mut bd, &mut fc.comp_mode[i]);
            }
        }
        if h.reference_mode != COMPOUND_REFERENCE {
            for i in 0..5 {
                diff_update(&mut bd, &mut fc.single_ref[i][0]);
                diff_update(&mut bd, &mut fc.single_ref[i][1]);
            }
        }
        if h.reference_mode != SINGLE_REFERENCE {
            for i in 0..5 {
                diff_update(&mut bd, &mut fc.comp_ref[i]);
            }
        }
        for i in 0..4 {
            for j in 0..9 {
                diff_update(&mut bd, &mut fc.y_mode[i][j]);
            }
        }
        for i in 0..16 {
            for j in 0..3 {
                diff_update(&mut bd, &mut fc.partition[i][j]);
            }
        }
        // mv_probs
        for j in 0..3 {
            update_mv_prob(&mut bd, &mut fc.mv_joint[j]);
        }
        for i in 0..2 {
            update_mv_prob(&mut bd, &mut fc.mv_sign[i]);
            for j in 0..10 {
                update_mv_prob(&mut bd, &mut fc.mv_class[i][j]);
            }
            update_mv_prob(&mut bd, &mut fc.mv_class0_bit[i]);
            for j in 0..10 {
                update_mv_prob(&mut bd, &mut fc.mv_bits[i][j]);
            }
        }
        for i in 0..2 {
            for j in 0..2 {
                for k in 0..3 {
                    update_mv_prob(&mut bd, &mut fc.mv_class0_fr[i][j][k]);
                }
            }
            for k in 0..3 {
                update_mv_prob(&mut bd, &mut fc.mv_fr[i][k]);
            }
        }
        if h.allow_hp {
            for i in 0..2 {
                update_mv_prob(&mut bd, &mut fc.mv_class0_hp[i]);
                update_mv_prob(&mut bd, &mut fc.mv_hp[i]);
            }
        }
    }
    if bd.past_end() {
        return Err(Error::Bad("compressed header cut short"));
    }
    Ok(())
}
