//! Parameter sets (7.3.2.1, 7.3.2.2, Annex E): the sequence parameter set with its VUI, and the
//! picture parameter set, with their scaling lists resolved by the fall-back rules (Table 7-2).
//! Every value is checked against what the spec allows before it is used; the VUI's numbers are
//! read, checked against the level's limits, and set aside when they are impossible.

use super::bits::BitReader;
use super::tables::*;
use super::Error;

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

/// The most macroblocks a frame may have: level 6.2's MaxFS (Table A-1), 8192x4352.
pub const MAX_FRAME_MBS: u32 = 139_264;
/// The widest or tallest picture in macroblocks: Sqrt(MaxFS * 8) at level 6.2 (A.3.1 f, g).
pub const MAX_SIDE_MBS: u32 = 1056;

/// MaxDpbMbs of Table A-1 by level_idc (and constraint_set3_flag for level 1b).
pub fn max_dpb_mbs(level_idc: u8, set3: bool, profile_idc: u8) -> u32 {
    match level_idc {
        9 => 396,
        10 => 396,
        11 if set3 && matches!(profile_idc, 66 | 77 | 88) => 396,
        11 => 900,
        12 | 13 | 20 => 2376,
        21 => 4752,
        22 | 30 => 8100,
        31 => 18000,
        32 => 20480,
        40 | 41 => 32768,
        42 => 34816,
        50 => 110_400,
        51 | 52 => 184_320,
        // level 6, 6.1, 6.2 and anything said above them
        _ => 696_320,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vui {
    pub sar: (u16, u16),
    pub full_range: bool,
    pub colour_primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    /// bitstream_restriction's values when present and possible.
    pub max_num_reorder_frames: Option<u32>,
    pub max_dec_frame_buffering: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sps {
    pub profile_idc: u8,
    pub constraint_set3: bool,
    pub level_idc: u8,
    pub id: u32,
    pub chroma_format_idc: u32,
    pub separate_colour_plane: bool,
    pub bit_depth_luma: u32,
    pub bit_depth_chroma: u32,
    pub transform_bypass: bool,
    pub scaling_present: bool,
    /// The scaling lists in zig-zag order after fall-back rule A (flat 16 when none are sent):
    /// 4x4 Intra Y, Cb, Cr, Inter Y, Cb, Cr; 8x8 Intra Y, Inter Y, Intra Cb, Inter Cb, Intra Cr, Inter Cr.
    pub scaling4: [[u8; 16]; 6],
    pub scaling8: [[u8; 64]; 6],
    pub log2_max_frame_num: u32,
    pub poc_type: u32,
    pub log2_max_poc_lsb: u32,
    pub delta_pic_order_always_zero: bool,
    pub offset_for_non_ref_pic: i32,
    pub offset_for_top_to_bottom_field: i32,
    pub offset_for_ref_frame: Vec<i32>,
    pub max_num_ref_frames: u32,
    pub gaps_allowed: bool,
    pub width_mbs: u32,
    pub height_map_units: u32,
    pub frame_mbs_only: bool,
    pub mbaff: bool,
    pub direct_8x8_inference: bool,
    /// Cropping in luma samples: left, right, top, bottom.
    pub crop: [u32; 4],
    pub vui: Vui,
}

impl Sps {
    /// FrameHeightInMbs (7-18).
    pub fn frame_height_mbs(&self) -> u32 {
        (2 - self.frame_mbs_only as u32) * self.height_map_units
    }
    /// ChromaArrayType (7.4.2.1.1).
    pub fn chroma_array_type(&self) -> u32 {
        if self.separate_colour_plane {
            0
        } else {
            self.chroma_format_idc
        }
    }
    /// MaxDpbFrames (A.3.1 h): from the level, at most 16.
    pub fn max_dpb_frames(&self) -> u32 {
        let mbs = self.width_mbs * self.frame_height_mbs();
        (max_dpb_mbs(self.level_idc, self.constraint_set3, self.profile_idc) / mbs.max(1)).clamp(1, 16)
    }
    /// How many frames the DPB holds: max_dec_frame_buffering when the VUI says it (checked),
    /// else MaxDpbFrames; never fewer than the reference frames.
    pub fn dpb_size(&self) -> u32 {
        let max = self.max_dpb_frames().max(self.max_num_ref_frames).min(16);
        let n = self.vui.max_dec_frame_buffering.unwrap_or(max);
        n.clamp(self.max_num_ref_frames.max(1), max.max(1))
    }
}

/// scaling_list() (7.3.2.1.1.1): the list in zig-zag order, or None when it says "use the
/// default".
fn scaling_list<const N: usize>(r: &mut BitReader) -> Result<Option<[u8; N]>, Error> {
    let mut list = [0u8; N];
    let mut last = 8i32;
    let mut next = 8i32;
    for j in 0..N {
        if next != 0 {
            let delta = r.se()?;
            if !(-128..=127).contains(&delta) {
                return Err(bad("h264: delta_scale out of range"));
            }
            next = (last + delta + 256) % 256;
            if j == 0 && next == 0 {
                return Ok(None);
            }
        }
        list[j] = if next == 0 { last as u8 } else { next as u8 };
        last = list[j] as i32;
    }
    Ok(Some(list))
}

/// Reads the scaling lists of an SPS or a PPS (`count` of them) by fall-back rule A, or rule B
/// when `fallback` gives the SPS's lists.
fn read_scaling(r: &mut BitReader, count: usize, fallback: Option<(&[[u8; 16]; 6], &[[u8; 64]; 6])>) -> Result<([[u8; 16]; 6], [[u8; 64]; 6]), Error> {
    let mut s4 = [[16u8; 16]; 6];
    let mut s8 = [[16u8; 64]; 6];
    for i in 0..12 {
        let present = i < count && r.flag();
        if i < 6 {
            let dflt = if i < 3 { DEFAULT_4X4_INTRA } else { DEFAULT_4X4_INTER };
            s4[i] = if present {
                scaling_list::<16>(r)?.unwrap_or(dflt)
            } else if i == 0 || i == 3 {
                match fallback {
                    Some((f4, _)) => f4[i],
                    None => dflt,
                }
            } else {
                s4[i - 1]
            };
        } else {
            let k = i - 6;
            let dflt = if k % 2 == 0 { DEFAULT_8X8_INTRA } else { DEFAULT_8X8_INTER };
            s8[k] = if present {
                scaling_list::<64>(r)?.unwrap_or(dflt)
            } else if k < 2 {
                match fallback {
                    Some((_, f8)) => f8[k],
                    None => dflt,
                }
            } else {
                s8[k - 2]
            };
        }
    }
    Ok((s4, s8))
}

fn hrd(r: &mut BitReader) -> Result<(), Error> {
    let cpb_cnt = r.ue()? + 1;
    if cpb_cnt > 32 {
        return Err(bad("h264: cpb_cnt_minus1 above 31"));
    }
    r.u(8);
    for _ in 0..cpb_cnt {
        r.ue()?;
        r.ue()?;
        r.u(1);
    }
    r.u(20);
    Ok(())
}

fn vui(r: &mut BitReader) -> Result<Vui, Error> {
    let mut v = Vui { sar: (1, 1), colour_primaries: 2, transfer: 2, matrix: 2, ..Default::default() };
    if r.flag() {
        let idc = r.u(8);
        // Table E-1
        const SAR: [(u16, u16); 17] = [(0, 0), (1, 1), (12, 11), (10, 11), (16, 11), (40, 33), (24, 11), (20, 11), (32, 11), (80, 33), (18, 11), (15, 11), (64, 33), (160, 99), (4, 3), (3, 2), (2, 1)];
        if idc == 255 {
            v.sar = (r.u(16) as u16, r.u(16) as u16);
        } else if (idc as usize) < SAR.len() {
            v.sar = SAR[idc as usize];
        }
        if v.sar.0 == 0 || v.sar.1 == 0 {
            v.sar = (1, 1);
        }
    }
    if r.flag() {
        r.u(1);
    }
    if r.flag() {
        r.u(3);
        v.full_range = r.flag();
        if r.flag() {
            v.colour_primaries = r.u(8) as u8;
            v.transfer = r.u(8) as u8;
            v.matrix = r.u(8) as u8;
        }
    }
    if r.flag() {
        r.ue()?;
        r.ue()?;
    }
    if r.flag() {
        r.u(32);
        r.u(32);
        r.u(1);
    }
    let nal = r.flag();
    if nal {
        hrd(r)?;
    }
    let vcl = r.flag();
    if vcl {
        hrd(r)?;
    }
    if nal || vcl {
        r.u(1);
    }
    r.u(1);
    if r.flag() {
        r.u(1);
        r.ue()?;
        r.ue()?;
        r.ue()?;
        r.ue()?;
        let reorder = r.ue()?;
        let dec = r.ue()?;
        if !r.overrun() && reorder <= dec && dec <= 16 {
            v.max_num_reorder_frames = Some(reorder);
            v.max_dec_frame_buffering = Some(dec);
        }
    }
    Ok(v)
}

/// seq_parameter_set_data() (7.3.2.1.1).
pub fn parse_sps(rbsp: &[u8]) -> Result<Sps, Error> {
    let mut r = BitReader::new(rbsp);
    let profile_idc = r.u(8) as u8;
    let flags = r.u(8);
    let level_idc = r.u(8) as u8;
    let id = r.ue()?;
    if id > 31 {
        return Err(bad("h264: seq_parameter_set_id above 31"));
    }
    let mut s = Sps {
        profile_idc,
        constraint_set3: flags & 0x10 != 0,
        level_idc,
        id,
        chroma_format_idc: 1,
        separate_colour_plane: false,
        bit_depth_luma: 8,
        bit_depth_chroma: 8,
        transform_bypass: false,
        scaling_present: false,
        scaling4: [[16; 16]; 6],
        scaling8: [[16; 64]; 6],
        log2_max_frame_num: 4,
        poc_type: 0,
        log2_max_poc_lsb: 4,
        delta_pic_order_always_zero: false,
        offset_for_non_ref_pic: 0,
        offset_for_top_to_bottom_field: 0,
        offset_for_ref_frame: Vec::new(),
        max_num_ref_frames: 0,
        gaps_allowed: false,
        width_mbs: 0,
        height_map_units: 0,
        frame_mbs_only: true,
        mbaff: false,
        direct_8x8_inference: false,
        crop: [0; 4],
        vui: Vui { sar: (1, 1), colour_primaries: 2, transfer: 2, matrix: 2, ..Default::default() },
    };
    if matches!(profile_idc, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        s.chroma_format_idc = r.ue()?;
        if s.chroma_format_idc > 3 {
            return Err(bad("h264: chroma_format_idc above 3"));
        }
        if s.chroma_format_idc == 3 {
            s.separate_colour_plane = r.flag();
        }
        let bl = r.ue()?;
        let bc = r.ue()?;
        if bl > 6 || bc > 6 {
            return Err(bad("h264: bit depth above 14"));
        }
        s.bit_depth_luma = 8 + bl;
        s.bit_depth_chroma = 8 + bc;
        s.transform_bypass = r.flag();
        s.scaling_present = r.flag();
        if s.scaling_present {
            let count = if s.chroma_format_idc != 3 { 8 } else { 12 };
            let (a, b) = read_scaling(&mut r, count, None)?;
            s.scaling4 = a;
            s.scaling8 = b;
        }
    }
    let lfn = r.ue()?;
    if lfn > 12 {
        return Err(bad("h264: log2_max_frame_num_minus4 above 12"));
    }
    s.log2_max_frame_num = lfn + 4;
    s.poc_type = r.ue()?;
    match s.poc_type {
        0 => {
            let l = r.ue()?;
            if l > 12 {
                return Err(bad("h264: log2_max_pic_order_cnt_lsb_minus4 above 12"));
            }
            s.log2_max_poc_lsb = l + 4;
        }
        1 => {
            s.delta_pic_order_always_zero = r.flag();
            s.offset_for_non_ref_pic = r.se()?;
            s.offset_for_top_to_bottom_field = r.se()?;
            let n = r.ue()?;
            if n > 255 {
                return Err(bad("h264: num_ref_frames_in_pic_order_cnt_cycle above 255"));
            }
            for _ in 0..n {
                s.offset_for_ref_frame.push(r.se()?);
            }
        }
        2 => {}
        _ => return Err(bad("h264: pic_order_cnt_type above 2")),
    }
    s.max_num_ref_frames = r.ue()?;
    if s.max_num_ref_frames > 16 {
        return Err(bad("h264: max_num_ref_frames above 16"));
    }
    s.gaps_allowed = r.flag();
    s.width_mbs = r.ue()?.saturating_add(1);
    s.height_map_units = r.ue()?.saturating_add(1);
    s.frame_mbs_only = r.flag();
    if !s.frame_mbs_only {
        s.mbaff = r.flag();
    }
    s.direct_8x8_inference = r.flag();
    let h = s.frame_height_mbs();
    if s.width_mbs > MAX_SIDE_MBS || h > MAX_SIDE_MBS || s.width_mbs * h > MAX_FRAME_MBS {
        return Err(bad("h264: picture larger than level 6.2 allows"));
    }
    if r.flag() {
        let cat = s.chroma_array_type();
        let (sw, sh) = match cat {
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        let cux = sw;
        let cuy = sh * (2 - s.frame_mbs_only as u32);
        let mut c = [0u32; 4];
        for v in c.iter_mut() {
            *v = r.ue()?;
        }
        let (l, rr, t, b) = (c[0] as u64 * cux as u64, c[1] as u64 * cux as u64, c[2] as u64 * cuy as u64, c[3] as u64 * cuy as u64);
        if l + rr >= s.width_mbs as u64 * 16 || t + b >= h as u64 * 16 {
            return Err(bad("h264: cropping larger than the picture"));
        }
        s.crop = [l as u32, rr as u32, t as u32, b as u32];
    }
    if r.flag() {
        // the VUI is advisory: a broken one is set aside, not the whole SPS
        let mut rv = r.clone();
        if let Ok(v) = vui(&mut rv) {
            if !rv.overrun() {
                s.vui = v;
            }
        }
    }
    if r.overrun() {
        return Err(bad("h264: sequence parameter set cut short"));
    }
    Ok(s)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SliceGroups {
    pub count: u32,
    pub map_type: u32,
    pub run_length: Vec<u32>,
    pub top_left: Vec<u32>,
    pub bottom_right: Vec<u32>,
    pub change_direction: bool,
    pub change_rate: u32,
    pub ids: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pps {
    pub id: u32,
    pub sps_id: u32,
    pub cabac: bool,
    pub bottom_field_pic_order_in_frame_present: bool,
    pub slice_groups: Option<SliceGroups>,
    pub num_ref_idx_default: [u32; 2],
    pub weighted_pred: bool,
    pub weighted_bipred_idc: u32,
    pub pic_init_qp: i32,
    pub chroma_qp_index_offset: i32,
    pub second_chroma_qp_index_offset: i32,
    pub deblocking_filter_control_present: bool,
    pub constrained_intra_pred: bool,
    pub redundant_pic_cnt_present: bool,
    pub transform_8x8_mode: bool,
    /// The lists this picture uses (the SPS's, or the PPS's own by fall-back rule A or B).
    pub scaling4: [[u8; 16]; 6],
    pub scaling8: [[u8; 64]; 6],
}

/// pic_parameter_set_rbsp() (7.3.2.2), read with the SPS it names (for its chroma format, its
/// size for slice group maps and its scaling lists).
pub fn parse_pps(rbsp: &[u8], spss: &[Option<Sps>]) -> Result<Pps, Error> {
    let mut r = BitReader::new(rbsp);
    let id = r.ue()?;
    if id > 255 {
        return Err(bad("h264: pic_parameter_set_id above 255"));
    }
    let sps_id = r.ue()?;
    let sps = spss.get(sps_id as usize).and_then(|s| s.as_ref()).ok_or(bad("h264: a PPS names an SPS not seen"))?;
    let cabac = r.flag();
    let bfp = r.flag();
    let groups = r.ue()? + 1;
    if groups > 8 {
        return Err(bad("h264: more than 8 slice groups"));
    }
    let pic_size_map_units = sps.width_mbs * sps.height_map_units;
    let slice_groups = if groups > 1 {
        let map_type = r.ue()?;
        let mut g = SliceGroups { count: groups, map_type, run_length: vec![], top_left: vec![], bottom_right: vec![], change_direction: false, change_rate: 1, ids: vec![] };
        match map_type {
            0 => {
                for _ in 0..groups {
                    g.run_length.push(r.ue()?.saturating_add(1));
                }
            }
            2 => {
                for _ in 0..groups - 1 {
                    let tl = r.ue()?;
                    let br = r.ue()?;
                    if tl > br || br >= pic_size_map_units || tl % sps.width_mbs > br % sps.width_mbs {
                        return Err(bad("h264: a slice group rectangle out of the picture"));
                    }
                    g.top_left.push(tl);
                    g.bottom_right.push(br);
                }
            }
            3..=5 => {
                g.change_direction = r.flag();
                g.change_rate = r.ue()?.saturating_add(1);
                if g.change_rate > pic_size_map_units {
                    return Err(bad("h264: slice_group_change_rate too large"));
                }
            }
            6 => {
                let n = r.ue()?.saturating_add(1);
                if n != pic_size_map_units {
                    return Err(bad("h264: slice group map of the wrong size"));
                }
                let bits = 32 - (groups - 1).leading_zeros();
                for _ in 0..n {
                    let v = r.u(bits);
                    if v >= groups {
                        return Err(bad("h264: slice_group_id out of range"));
                    }
                    g.ids.push(v);
                }
            }
            1 => {}
            _ => return Err(bad("h264: slice_group_map_type above 6")),
        }
        Some(g)
    } else {
        None
    };
    let l0 = r.ue()? + 1;
    let l1 = r.ue()? + 1;
    if l0 > 32 || l1 > 32 {
        return Err(bad("h264: num_ref_idx_default_active above 32"));
    }
    let weighted_pred = r.flag();
    let weighted_bipred_idc = r.u(2);
    if weighted_bipred_idc > 2 {
        return Err(bad("h264: weighted_bipred_idc 3"));
    }
    let qp = r.se()?;
    let qs = r.se()?;
    let qp_min = -26 - 6 * (sps.bit_depth_luma as i32 - 8);
    if qp < qp_min || qp > 25 || !(-26..=25).contains(&qs) {
        return Err(bad("h264: pic_init_qp out of range"));
    }
    let cqo = r.se()?;
    if !(-12..=12).contains(&cqo) {
        return Err(bad("h264: chroma_qp_index_offset out of range"));
    }
    let mut p = Pps {
        id,
        sps_id,
        cabac,
        bottom_field_pic_order_in_frame_present: bfp,
        slice_groups,
        num_ref_idx_default: [l0, l1],
        weighted_pred,
        weighted_bipred_idc,
        pic_init_qp: 26 + qp,
        chroma_qp_index_offset: cqo,
        second_chroma_qp_index_offset: cqo,
        deblocking_filter_control_present: r.flag(),
        constrained_intra_pred: r.flag(),
        redundant_pic_cnt_present: r.flag(),
        transform_8x8_mode: false,
        scaling4: sps.scaling4,
        scaling8: sps.scaling8,
    };
    if r.overrun() {
        return Err(bad("h264: picture parameter set cut short"));
    }
    if r.more_rbsp_data() {
        p.transform_8x8_mode = r.flag();
        if r.flag() {
            let count = 6 + if sps.chroma_format_idc != 3 { 2 } else { 6 } * p.transform_8x8_mode as usize;
            let fb = if sps.scaling_present { Some((&sps.scaling4, &sps.scaling8)) } else { None };
            let (a, b) = read_scaling(&mut r, count, fb)?;
            p.scaling4 = a;
            p.scaling8 = b;
        }
        let s = r.se()?;
        if !(-12..=12).contains(&s) {
            return Err(bad("h264: second_chroma_qp_index_offset out of range"));
        }
        p.second_chroma_qp_index_offset = s;
        if r.overrun() {
            return Err(bad("h264: picture parameter set cut short"));
        }
    }
    Ok(p)
}
