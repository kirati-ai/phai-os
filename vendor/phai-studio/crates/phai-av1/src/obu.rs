//! OBUs (spec 5.3, 6.2) in both framings, the low-overhead one (5.2: each OBU carries its size,
//! as Matroska's V_AV1, MP4's av01 and IVF hold them) and the length-delimited one (Annex B), and
//! the sequence header (5.5, 6.4).

use super::bits::{leb128, BitReader};
use super::consts::*;
use super::Error;

pub const OBU_SEQUENCE_HEADER: u8 = 1;
pub const OBU_TEMPORAL_DELIMITER: u8 = 2;
pub const OBU_FRAME_HEADER: u8 = 3;
pub const OBU_TILE_GROUP: u8 = 4;
pub const OBU_METADATA: u8 = 5;
pub const OBU_FRAME: u8 = 6;
pub const OBU_REDUNDANT_FRAME_HEADER: u8 = 7;
pub const OBU_TILE_LIST: u8 = 8;
pub const OBU_PADDING: u8 = 15;

/// One OBU: its type, layer ids and payload (after the header and size).
#[derive(Clone, Copy, Debug)]
pub struct Obu<'a> {
    pub kind: u8,
    pub has_extension: bool,
    pub temporal_id: u32,
    pub spatial_id: u32,
    pub payload: &'a [u8],
}

/// open_bitstream_unit(sz) (5.3.1) without the payload: the header (5.3.2-5.3.3) and the size.
/// `sz` is the bytes the OBU may take (all that is left, or Annex B's obu_length). Gives the OBU
/// and the bytes it took.
pub fn read_obu(data: &[u8], sz: usize) -> Result<(Obu<'_>, usize), Error> {
    let data = &data[..sz.min(data.len())];
    let h = *data.first().ok_or(Error::Bad("an empty AV1 OBU"))?;
    if h & 0x80 != 0 {
        return Err(Error::Bad("an AV1 OBU with its forbidden bit set"));
    }
    let kind = (h >> 3) & 15;
    let has_extension = h & 4 != 0;
    let has_size = h & 2 != 0;
    let mut pos = 1;
    let (mut temporal_id, mut spatial_id) = (0, 0);
    if has_extension {
        let e = *data.get(1).ok_or(Error::Bad("an AV1 OBU extension cut short"))?;
        temporal_id = (e >> 5) as u32;
        spatial_id = ((e >> 3) & 3) as u32;
        pos = 2;
    }
    let size = if has_size {
        let (v, n) = leb128(&data[pos..])?;
        pos += n;
        v
    } else {
        // obu_size = sz - 1 - obu_extension_flag
        (data.len() - pos) as u64
    };
    if size > (data.len() - pos) as u64 {
        return Err(Error::Bad("an AV1 OBU larger than its data"));
    }
    let size = size as usize;
    Ok((Obu { kind, has_extension, temporal_id, spatial_id, payload: &data[pos..pos + size] }, pos + size))
}

/// The OBUs of a packet in the low-overhead format (5.2), one after another.
pub fn split_low_overhead(mut data: &[u8]) -> Result<Vec<Obu<'_>>, Error> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let (o, n) = read_obu(data, data.len())?;
        out.push(o);
        data = &data[n..];
    }
    Ok(out)
}

/// The OBUs of one or more temporal units in the length-delimited format (Annex B):
/// temporal_unit_size, then frame units each with frame_unit_size, then OBUs each with
/// obu_length.
pub fn split_annex_b(mut data: &[u8]) -> Result<Vec<Obu<'_>>, Error> {
    const BAD: Error = Error::Bad("an Annex B length larger than its data");
    let mut out = Vec::new();
    while !data.is_empty() {
        let (tu, n) = leb128(data)?;
        data = &data[n..];
        if tu > data.len() as u64 {
            return Err(BAD);
        }
        let (mut unit, rest) = data.split_at(tu as usize);
        data = rest;
        while !unit.is_empty() {
            let (fu, n) = leb128(unit)?;
            unit = &unit[n..];
            if fu > unit.len() as u64 {
                return Err(BAD);
            }
            let (mut frame, rest) = unit.split_at(fu as usize);
            unit = rest;
            while !frame.is_empty() {
                let (len, n) = leb128(frame)?;
                frame = &frame[n..];
                if len > frame.len() as u64 || len == 0 {
                    return Err(BAD);
                }
                let (o, _) = read_obu(frame, len as usize)?;
                out.push(o);
                frame = &frame[len as usize..];
            }
        }
    }
    Ok(out)
}

/// The sequence header (5.5): everything later frames need, and the operating point chosen
/// (always the first, which holds every layer the stream has).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SequenceHeader {
    pub profile: u32,
    pub still_picture: bool,
    pub reduced_still_picture_header: bool,
    pub timing_info_present: bool,
    pub equal_picture_interval: bool,
    pub decoder_model_info_present: bool,
    pub buffer_removal_time_length: u32,
    pub frame_presentation_time_length: u32,
    pub operating_points: usize,
    pub operating_point_idc: [u32; 32],
    pub decoder_model_present_for_op: [bool; 32],
    /// OperatingPointIdc of the chosen operating point (0: no scalability).
    pub op_idc: u32,
    pub frame_width_bits: u32,
    pub frame_height_bits: u32,
    pub max_frame_width: u32,
    pub max_frame_height: u32,
    pub frame_id_numbers_present: bool,
    pub delta_frame_id_length: u32,
    pub additional_frame_id_length: u32,
    pub use_128x128_superblock: bool,
    pub enable_filter_intra: bool,
    pub enable_intra_edge_filter: bool,
    pub enable_interintra_compound: bool,
    pub enable_masked_compound: bool,
    pub enable_warped_motion: bool,
    pub enable_dual_filter: bool,
    pub enable_order_hint: bool,
    pub enable_jnt_comp: bool,
    pub enable_ref_frame_mvs: bool,
    pub seq_force_screen_content_tools: u32,
    pub seq_force_integer_mv: u32,
    pub order_hint_bits: u32,
    pub enable_superres: bool,
    pub enable_cdef: bool,
    pub enable_restoration: bool,
    pub bit_depth: u32,
    pub mono_chrome: bool,
    pub num_planes: usize,
    pub color_primaries: u32,
    pub transfer_characteristics: u32,
    pub matrix_coefficients: u32,
    pub color_range: bool,
    pub subsampling_x: bool,
    pub subsampling_y: bool,
    pub chroma_sample_position: u32,
    pub separate_uv_delta_q: bool,
    pub film_grain_params_present: bool,
}

impl SequenceHeader {
    /// sequence_header_obu (5.5.1).
    pub fn parse(data: &[u8]) -> Result<SequenceHeader, Error> {
        let mut r = BitReader::new(data);
        let mut s = SequenceHeader { profile: r.f(3)?, ..Default::default() };
        if s.profile > 2 {
            return Err(Error::Bad("an AV1 profile above 2"));
        }
        s.still_picture = r.flag()?;
        s.reduced_still_picture_header = r.flag()?;
        if s.reduced_still_picture_header {
            s.operating_points = 1;
            r.f(5)?; // seq_level_idx[0]
        } else {
            s.timing_info_present = r.flag()?;
            if s.timing_info_present {
                r.f(32)?; // num_units_in_display_tick
                r.f(32)?; // time_scale
                s.equal_picture_interval = r.flag()?;
                if s.equal_picture_interval {
                    r.uvlc()?; // num_ticks_per_picture_minus_1
                }
                s.decoder_model_info_present = r.flag()?;
            }
            let mut buffer_delay_length = 0;
            if s.decoder_model_info_present {
                buffer_delay_length = r.f(5)? + 1;
                r.f(32)?; // num_units_in_decoding_tick
                s.buffer_removal_time_length = r.f(5)? + 1;
                s.frame_presentation_time_length = r.f(5)? + 1;
            }
            let initial_display_delay_present = r.flag()?;
            s.operating_points = r.f(5)? as usize + 1;
            for i in 0..s.operating_points {
                s.operating_point_idc[i] = r.f(12)?;
                let level = r.f(5)?;
                if level > 7 {
                    r.f(1)?; // seq_tier
                }
                if s.decoder_model_info_present {
                    s.decoder_model_present_for_op[i] = r.flag()?;
                    if s.decoder_model_present_for_op[i] {
                        r.f(buffer_delay_length)?; // decoder_buffer_delay
                        r.f(buffer_delay_length)?; // encoder_buffer_delay
                        r.f(1)?; // low_delay_mode_flag
                    }
                }
                if initial_display_delay_present && r.flag()? {
                    r.f(4)?; // initial_display_delay_minus_1
                }
            }
        }
        // choose_operating_point(): the first, which holds every layer
        s.op_idc = s.operating_point_idc[0];
        s.frame_width_bits = r.f(4)? + 1;
        s.frame_height_bits = r.f(4)? + 1;
        s.max_frame_width = r.f(s.frame_width_bits)? + 1;
        s.max_frame_height = r.f(s.frame_height_bits)? + 1;
        s.frame_id_numbers_present = if s.reduced_still_picture_header { false } else { r.flag()? };
        if s.frame_id_numbers_present {
            s.delta_frame_id_length = r.f(4)? + 2;
            s.additional_frame_id_length = r.f(3)? + 1;
        }
        s.use_128x128_superblock = r.flag()?;
        s.enable_filter_intra = r.flag()?;
        s.enable_intra_edge_filter = r.flag()?;
        if s.reduced_still_picture_header {
            s.seq_force_screen_content_tools = SELECT_SCREEN_CONTENT_TOOLS;
            s.seq_force_integer_mv = SELECT_INTEGER_MV;
        } else {
            s.enable_interintra_compound = r.flag()?;
            s.enable_masked_compound = r.flag()?;
            s.enable_warped_motion = r.flag()?;
            s.enable_dual_filter = r.flag()?;
            s.enable_order_hint = r.flag()?;
            if s.enable_order_hint {
                s.enable_jnt_comp = r.flag()?;
                s.enable_ref_frame_mvs = r.flag()?;
            }
            s.seq_force_screen_content_tools = if r.flag()? { SELECT_SCREEN_CONTENT_TOOLS } else { r.f(1)? };
            if s.seq_force_screen_content_tools > 0 {
                s.seq_force_integer_mv = if r.flag()? { SELECT_INTEGER_MV } else { r.f(1)? };
            } else {
                s.seq_force_integer_mv = SELECT_INTEGER_MV;
            }
            if s.enable_order_hint {
                s.order_hint_bits = r.f(3)? + 1;
            }
        }
        s.enable_superres = r.flag()?;
        s.enable_cdef = r.flag()?;
        s.enable_restoration = r.flag()?;
        s.color_config(&mut r)?;
        s.film_grain_params_present = r.flag()?;
        Ok(s)
    }

    /// color_config (5.5.2).
    fn color_config(&mut self, r: &mut BitReader) -> Result<(), Error> {
        let high_bitdepth = r.flag()?;
        self.bit_depth = if self.profile == 2 && high_bitdepth {
            if r.flag()? {
                12
            } else {
                10
            }
        } else if high_bitdepth {
            10
        } else {
            8
        };
        self.mono_chrome = if self.profile == 1 { false } else { r.flag()? };
        self.num_planes = if self.mono_chrome { 1 } else { 3 };
        if r.flag()? {
            self.color_primaries = r.f(8)?;
            self.transfer_characteristics = r.f(8)?;
            self.matrix_coefficients = r.f(8)?;
        } else {
            self.color_primaries = CP_UNSPECIFIED;
            self.transfer_characteristics = TC_UNSPECIFIED;
            self.matrix_coefficients = MC_UNSPECIFIED;
        }
        if self.mono_chrome {
            self.color_range = r.flag()?;
            self.subsampling_x = true;
            self.subsampling_y = true;
            self.chroma_sample_position = CSP_UNKNOWN;
            self.separate_uv_delta_q = false;
            return Ok(());
        } else if self.color_primaries == CP_BT_709 && self.transfer_characteristics == TC_SRGB && self.matrix_coefficients == MC_IDENTITY {
            self.color_range = true;
            self.subsampling_x = false;
            self.subsampling_y = false;
        } else {
            self.color_range = r.flag()?;
            if self.profile == 0 {
                self.subsampling_x = true;
                self.subsampling_y = true;
            } else if self.profile == 1 {
                self.subsampling_x = false;
                self.subsampling_y = false;
            } else if self.bit_depth == 12 {
                self.subsampling_x = r.flag()?;
                self.subsampling_y = if self.subsampling_x { r.flag()? } else { false };
            } else {
                self.subsampling_x = true;
                self.subsampling_y = false;
            }
            if self.subsampling_x && self.subsampling_y {
                self.chroma_sample_position = r.f(2)?;
            }
        }
        self.separate_uv_delta_q = r.flag()?;
        Ok(())
    }
}
