//! SBC (Subband Codec) encoder and decoder following A2DP chapter 12
//!
//! - Uses `f32` for analysis and synthesis filterbanks (transparent, overflow-free, fast
//!   scalar FPU, zero `unsafe`).
//! - Encoding one frame via [`Encoder::encode_into`] performs **zero heap allocations**.
//! - Supports all 4 sample rates (16, 32, 44.1, 48 kHz), all 4 channel modes (mono, dual
//!   channel, stereo, joint stereo), 4 or 8 subbands, 4/8/12/16 blocks, Loudness or SNR
//!   allocation, and bitpools 2..=250 (within per-mode A2DP limits).

use crate::sbc_tables::{
    FilterTables4, FilterTables8, CRC8_INIT, CRC8_POLY, LOUDNESS_OFFSET_4, LOUDNESS_OFFSET_8,
    SBC_SYNCWORD,
};

/// Maximum encoded SBC frame size in bytes (DualChannel, 8 subbands, 16 blocks, bitpool 128 = 524 bytes).
pub const MAX_FRAME_LEN: usize = 528;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleRate {
    Hz16000 = 0,
    Hz32000 = 1,
    Hz44100 = 2,
    Hz48000 = 3,
}

impl SampleRate {
    pub fn hz(self) -> u32 {
        match self {
            SampleRate::Hz16000 => 16_000,
            SampleRate::Hz32000 => 32_000,
            SampleRate::Hz44100 => 44_100,
            SampleRate::Hz48000 => 48_000,
        }
    }

    pub fn from_bits(b: u8) -> Self {
        match b & 3 {
            0 => SampleRate::Hz16000,
            1 => SampleRate::Hz32000,
            2 => SampleRate::Hz44100,
            _ => SampleRate::Hz48000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelMode {
    Mono = 0,
    DualChannel = 1,
    Stereo = 2,
    JointStereo = 3,
}

impl ChannelMode {
    pub fn channels(self) -> usize {
        if self == ChannelMode::Mono { 1 } else { 2 }
    }

    pub fn from_bits(b: u8) -> Self {
        match b & 3 {
            0 => ChannelMode::Mono,
            1 => ChannelMode::DualChannel,
            2 => ChannelMode::Stereo,
            _ => ChannelMode::JointStereo,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocks {
    B4 = 0,
    B8 = 1,
    B12 = 2,
    B16 = 3,
}

impl Blocks {
    pub fn count(self) -> usize {
        match self {
            Blocks::B4 => 4,
            Blocks::B8 => 8,
            Blocks::B12 => 12,
            Blocks::B16 => 16,
        }
    }

    pub fn from_bits(b: u8) -> Self {
        match b & 3 {
            0 => Blocks::B4,
            1 => Blocks::B8,
            2 => Blocks::B12,
            _ => Blocks::B16,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subbands {
    S4 = 0,
    S8 = 1,
}

impl Subbands {
    pub fn count(self) -> usize {
        if self == Subbands::S4 { 4 } else { 8 }
    }

    pub fn from_bits(b: u8) -> Self {
        if (b & 1) == 0 { Subbands::S4 } else { Subbands::S8 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocMethod {
    Loudness = 0,
    Snr = 1,
}

impl AllocMethod {
    pub fn from_bits(b: u8) -> Self {
        if (b & 1) == 0 { AllocMethod::Loudness } else { AllocMethod::Snr }
    }
}

/// Complete SBC stream configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub sample_rate: SampleRate,
    pub channel_mode: ChannelMode,
    pub blocks: Blocks,
    pub subbands: Subbands,
    pub alloc_method: AllocMethod,
    pub bitpool: u8,
}

impl Config {
    /// Maximum legal bitpool for this mode/subbands (A2DP 4.3.2.6 / chapter 12).
    pub fn max_bitpool(self) -> u8 {
        let s = self.subbands.count() as u16;
        let max_by_mode = match self.channel_mode {
            ChannelMode::Mono | ChannelMode::DualChannel => 16 * s,
            ChannelMode::Stereo | ChannelMode::JointStereo => 32 * s,
        };
        max_by_mode.min(250) as u8
    }

    /// Validate that `bitpool` is in `2..=max_bitpool()`.
    pub fn validate(self) -> Result<(), SbcError> {
        if self.bitpool < 2 || self.bitpool > self.max_bitpool() {
            return Err(SbcError::InvalidBitpool);
        }
        Ok(())
    }

    /// Samples per channel in one SBC frame (`blocks * subbands`).
    pub fn samples_per_channel(self) -> usize {
        self.blocks.count() * self.subbands.count()
    }

    /// Total interleaved `i16` samples in one SBC frame.
    pub fn pcm_len(self) -> usize {
        self.samples_per_channel() * self.channel_mode.channels()
    }

    /// Exact encoded frame length in bytes (A2DP chapter 12).
    pub fn frame_length(self) -> usize {
        let nrof_channels = self.channel_mode.channels();
        let nrof_subbands = self.subbands.count();
        let nrof_blocks = self.blocks.count();
        let bitpool = self.bitpool as usize;
        let sf_bytes = (4 * nrof_subbands * nrof_channels) / 8;
        let payload_bits = match self.channel_mode {
            ChannelMode::Mono | ChannelMode::DualChannel => nrof_blocks * nrof_channels * bitpool,
            ChannelMode::Stereo => nrof_blocks * bitpool,
            ChannelMode::JointStereo => nrof_subbands + nrof_blocks * bitpool,
        };
        4 + sf_bytes + payload_bits.div_ceil(8)
    }

    /// Bit rate in bits per second.
    pub fn bit_rate(self) -> u32 {
        let frame_bits = (self.frame_length() as u64) * 8;
        let spc = self.samples_per_channel() as u64;
        ((frame_bits * self.sample_rate.hz() as u64) / spc) as u32
    }

    /// Recommended high-quality A2DP configuration (44.1 kHz, Joint Stereo, 8 subbands, 16 blocks, Loudness, bitpool 53).
    pub const fn high_quality_44100() -> Self {
        Self {
            sample_rate: SampleRate::Hz44100,
            channel_mode: ChannelMode::JointStereo,
            blocks: Blocks::B16,
            subbands: Subbands::S8,
            alloc_method: AllocMethod::Loudness,
            bitpool: 53,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SbcError {
    InvalidBitpool,
    BufferTooSmall,
    Truncated,
    BadSync,
    BadCrc,
    BadHeader,
}

/// Bit-level CRC-8 calculator (A2DP chapter 12, poly `0x1D`, init `0x0F`).
struct Crc8(u8);

impl Crc8 {
    fn new() -> Self {
        Self(CRC8_INIT)
    }

    fn feed_bits(&mut self, value: u8, nbits: u8) {
        for i in (0..nbits).rev() {
            let bit = (value >> i) & 1;
            let msb = (self.0 >> 7) & 1;
            self.0 <<= 1;
            if (bit ^ msb) != 0 {
                self.0 ^= CRC8_POLY;
            }
        }
    }

    fn finish(self) -> u8 {
        self.0
    }
}

/// Zero-allocation bit writer into a caller-provided `&mut [u8]`.
struct BitWriter<'a> {
    buf: &'a mut [u8],
    bit_pos: usize,
}

impl<'a> BitWriter<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, bit_pos: 0 }
    }

    fn write(&mut self, val: u32, nbits: u8) {
        if nbits == 0 {
            return;
        }
        for i in (0..nbits).rev() {
            let byte_idx = self.bit_pos >> 3;
            let shift = 7 - (self.bit_pos & 7);
            if shift == 7 {
                self.buf[byte_idx] = 0;
            }
            if ((val >> i) & 1) != 0 {
                self.buf[byte_idx] |= 1 << shift;
            }
            self.bit_pos += 1;
        }
    }

    fn align_byte(&mut self) {
        let rem = self.bit_pos & 7;
        if rem != 0 {
            self.write(0, (8 - rem) as u8);
        }
    }

    fn bytes_written(&self) -> usize {
        self.bit_pos.div_ceil(8)
    }
}

/// Bounds-checked bit reader.
struct BitReader<'a> {
    buf: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, bit_pos: 0 }
    }

    fn read(&mut self, nbits: u8) -> Result<u32, SbcError> {
        if nbits == 0 {
            return Ok(0);
        }
        let mut out = 0u32;
        for _ in 0..nbits {
            let byte_idx = self.bit_pos >> 3;
            let byte = *self.buf.get(byte_idx).ok_or(SbcError::Truncated)?;
            let shift = 7 - (self.bit_pos & 7);
            out = (out << 1) | ((byte >> shift) & 1) as u32;
            self.bit_pos += 1;
        }
        Ok(out)
    }
}

/// A2DP chapter 12 bit allocation for one channel (or mono/dual).
fn calculate_bit_allocation(
    cfg: Config,
    scale_factor: &[[u8; 8]; 2],
    bits: &mut [[u8; 8]; 2],
) {
    let nrof_subbands = cfg.subbands.count();
    let nrof_channels = cfg.channel_mode.channels();
    let sr_idx = cfg.sample_rate as usize;
    let is_joint_or_stereo = matches!(cfg.channel_mode, ChannelMode::Stereo | ChannelMode::JointStereo);

    let ch_groups = if is_joint_or_stereo { 1 } else { nrof_channels };
    let mut bitneed = [[0i32; 8]; 2];

    for ch in 0..nrof_channels {
        for sb in 0..nrof_subbands {
            if cfg.alloc_method == AllocMethod::Snr {
                bitneed[ch][sb] = scale_factor[ch][sb] as i32;
            } else {
                let loudness = if cfg.subbands == Subbands::S4 {
                    LOUDNESS_OFFSET_4[sr_idx][sb] as i32
                } else {
                    LOUDNESS_OFFSET_8[sr_idx][sb] as i32
                };
                if scale_factor[ch][sb] == 0 {
                    bitneed[ch][sb] = -5;
                } else {
                    let v = scale_factor[ch][sb] as i32 - loudness;
                    bitneed[ch][sb] = if v > 0 { v / 2 } else { v };
                }
            }
        }
    }

    // where the next of the remaining bits goes: with one channel its next subband, with two taken together the other channel of
    // the same subband, then the next subband (A2DP 12.6.3.1 and 12.6.3.2). A speaker counts the same way: another order here,
    // and it reads every sample after it from the wrong place
    let after = |ch: usize, sb: usize| if !is_joint_or_stereo { (ch, sb + 1) } else if ch == 0 { (1, sb) } else { (0, sb + 1) };
    let pool = cfg.bitpool as i32;
    let group_channels = if is_joint_or_stereo { 2 } else { 1 };

    for grp in 0..ch_groups {
        let ch_start = if is_joint_or_stereo { 0 } else { grp };
        let ch_end = ch_start + group_channels;

        let mut max_bitneed = i32::MIN;
        for ch in ch_start..ch_end {
            for sb in 0..nrof_subbands {
                if bitneed[ch][sb] > max_bitneed {
                    max_bitneed = bitneed[ch][sb];
                }
            }
        }

        let mut bitcount = 0i32;
        let mut slicecount = 0i32;
        let mut bitslice = max_bitneed + 1;

        loop {
            bitslice -= 1;
            bitcount += slicecount;
            slicecount = 0;
            for ch in ch_start..ch_end {
                for sb in 0..nrof_subbands {
                    let bn = bitneed[ch][sb];
                    if bn > bitslice + 1 && bn < bitslice + 16 {
                        slicecount += 1;
                    } else if bn == bitslice + 1 {
                        slicecount += 2;
                    }
                }
            }
            if bitcount + slicecount >= pool {
                break;
            }
        }

        if bitcount + slicecount == pool {
            bitcount += slicecount;
            bitslice -= 1;
        }

        for ch in ch_start..ch_end {
            for sb in 0..nrof_subbands {
                let bn = bitneed[ch][sb];
                if bn < bitslice + 2 {
                    bits[ch][sb] = 0;
                } else {
                    bits[ch][sb] = (bn - bitslice).min(16) as u8;
                }
            }
        }

        let (mut ch, mut sb) = (ch_start, 0usize);
        while bitcount < pool && ch < ch_end && sb < nrof_subbands {
            if bits[ch][sb] >= 2 && bits[ch][sb] < 16 {
                bits[ch][sb] += 1;
                bitcount += 1;
            } else if bitneed[ch][sb] == bitslice + 1 && pool > bitcount + 1 {
                bits[ch][sb] = 2;
                bitcount += 2;
            }
            (ch, sb) = after(ch, sb);
        }

        let (mut ch, mut sb) = (ch_start, 0usize);
        while bitcount < pool && ch < ch_end && sb < nrof_subbands {
            if bits[ch][sb] < 16 {
                bits[ch][sb] += 1;
                bitcount += 1;
            }
            (ch, sb) = after(ch, sb);
        }
    }
}

/// SBC Encoder (zero allocations per frame).
pub struct Encoder {
    cfg: Config,
    t4: FilterTables4,
    t8: FilterTables8,
    x4: [[f32; 40]; 2],
    x8: [[f32; 80]; 2],
}

impl Encoder {
    pub fn new(cfg: Config) -> Result<Self, SbcError> {
        cfg.validate()?;
        Ok(Self {
            cfg,
            t4: FilterTables4::new(),
            t8: FilterTables8::new(),
            x4: [[0.0; 40]; 2],
            x8: [[0.0; 80]; 2],
        })
    }

    pub fn config(&self) -> Config {
        self.cfg
    }

    /// Encode one frame of interleaved `i16` PCM samples into `out` with **zero heap allocations**.
    pub fn encode_into(&mut self, pcm: &[i16], out: &mut [u8]) -> Result<usize, SbcError> {
        let cfg = self.cfg;
        let frame_len = cfg.frame_length();
        if out.len() < frame_len {
            return Err(SbcError::BufferTooSmall);
        }
        let nch = cfg.channel_mode.channels();
        let nsb = cfg.subbands.count();
        let nblk = cfg.blocks.count();
        if pcm.len() < nch * nsb * nblk {
            return Err(SbcError::Truncated);
        }

        let mut sb_sample = [[[0.0f32; 8]; 16]; 2];
        for blk in 0..nblk {
            for ch in 0..nch {
                let mut block_in = [0.0f32; 8];
                for s in 0..nsb {
                    block_in[s] = pcm[(blk * nsb + s) * nch + ch] as f32;
                }
                if cfg.subbands == Subbands::S4 {
                    analyze_4(&mut self.x4[ch], &self.t4, &block_in[..4], &mut sb_sample[ch][blk][..4]);
                } else {
                    analyze_8(&mut self.x8[ch], &self.t8, &block_in[..8], &mut sb_sample[ch][blk][..8]);
                }
            }
        }

        // Compute scale factors before optional joint stereo.
        let mut scale_factor = [[0u8; 8]; 2];
        for ch in 0..nch {
            for sb in 0..nsb {
                let mut peak = 0.0f32;
                for blk in 0..nblk {
                    let a = sb_sample[ch][blk][sb].abs();
                    if a > peak {
                        peak = a;
                    }
                }
                scale_factor[ch][sb] = compute_scale_factor(peak);
            }
        }

        // Joint stereo decision per subband (0..nsb-1; last subband is never joined).
        let mut join = [false; 8];
        if cfg.channel_mode == ChannelMode::JointStereo {
            for sb in 0..(nsb - 1) {
                let mut sum_lr = 0.0f32;
                let mut sum_ms = 0.0f32;
                for blk in 0..nblk {
                    let l = sb_sample[0][blk][sb];
                    let r = sb_sample[1][blk][sb];
                    let m = (l + r) * 0.5;
                    let s = (l - r) * 0.5;
                    sum_lr = sum_lr.max(l.abs()).max(r.abs());
                    sum_ms = sum_ms.max(m.abs()).max(s.abs());
                }
                let sf_lr = compute_scale_factor(sum_lr);
                let sf_ms = compute_scale_factor(sum_ms);
                if sf_ms < sf_lr {
                    join[sb] = true;
                    for blk in 0..nblk {
                        let l = sb_sample[0][blk][sb];
                        let r = sb_sample[1][blk][sb];
                        sb_sample[0][blk][sb] = (l + r) * 0.5;
                        sb_sample[1][blk][sb] = (l - r) * 0.5;
                    }
                    let mut peak0 = 0.0f32;
                    let mut peak1 = 0.0f32;
                    for blk in 0..nblk {
                        peak0 = peak0.max(sb_sample[0][blk][sb].abs());
                        peak1 = peak1.max(sb_sample[1][blk][sb].abs());
                    }
                    scale_factor[0][sb] = compute_scale_factor(peak0);
                    scale_factor[1][sb] = compute_scale_factor(peak1);
                }
            }
        }

        // Compute bit allocation.
        let mut bits = [[0u8; 8]; 2];
        calculate_bit_allocation(cfg, &scale_factor, &mut bits);

        // Header bytes.
        let h1 = ((cfg.sample_rate as u8) << 6)
            | ((cfg.blocks as u8) << 4)
            | ((cfg.channel_mode as u8) << 2)
            | ((cfg.alloc_method as u8) << 1)
            | (cfg.subbands as u8);
        let h2 = cfg.bitpool;

        // CRC-8 over header bytes [1, 2], join flags (if joint stereo), and scale factors.
        let mut crc = Crc8::new();
        crc.feed_bits(h1, 8);
        crc.feed_bits(h2, 8);
        if cfg.channel_mode == ChannelMode::JointStereo {
            for &j in &join[..nsb - 1] {
                crc.feed_bits(j as u8, 1);
            }
            crc.feed_bits(0, 1);
        }
        for ch in 0..nch {
            for sb in 0..nsb {
                crc.feed_bits(scale_factor[ch][sb], 4);
            }
        }

        out[0] = SBC_SYNCWORD;
        out[1] = h1;
        out[2] = h2;
        out[3] = crc.finish();

        let mut w = BitWriter::new(&mut out[4..frame_len]);
        if cfg.channel_mode == ChannelMode::JointStereo {
            for &j in &join[..nsb - 1] {
                w.write(j as u32, 1);
            }
            w.write(0, 1);
        }
        for ch in 0..nch {
            for sb in 0..nsb {
                w.write(scale_factor[ch][sb] as u32, 4);
            }
        }
        for blk in 0..nblk {
            for ch in 0..nch {
                for sb in 0..nsb {
                    let nb = bits[ch][sb];
                    if nb > 0 {
                        let sf = (1u32 << (scale_factor[ch][sb] as u32 + 1)) as f32;
                        let levels = ((1u32 << nb) - 1) as f32;
                        // A2DP v1.3.2 §12.7.5 + §12.6.4: decoder reconstructs bin midpoint
                        // `(2q + 1) / levels - 1`, so encoder takes floor(scaled).
                        let scaled = (sb_sample[ch][blk][sb] / sf + 1.0) * 0.5 * levels;
                        let q = scaled.floor().clamp(0.0, levels - 1.0) as u32;
                        w.write(q, nb);
                    }
                }
            }
        }
        w.align_byte();
        Ok(4 + w.bytes_written())
    }
}

/// SBC Decoder.
pub struct Decoder {
    t4: FilterTables4,
    t8: FilterTables8,
    v4: [[f32; 80]; 2],
    v8: [[f32; 160]; 2],
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            t4: FilterTables4::new(),
            t8: FilterTables8::new(),
            v4: [[0.0; 80]; 2],
            v8: [[0.0; 160]; 2],
        }
    }

    /// Decode one SBC frame from `input`, appending interleaved `i16` PCM samples to `out`.
    /// Returns `(config, bytes_consumed)`. Never panics on malformed input.
    pub fn decode_frame(&mut self, input: &[u8], out: &mut Vec<i16>) -> Result<(Config, usize), SbcError> {
        if input.len() < 4 {
            return Err(SbcError::Truncated);
        }
        if input[0] != SBC_SYNCWORD {
            return Err(SbcError::BadSync);
        }
        let h1 = input[1];
        let cfg = Config {
            sample_rate: SampleRate::from_bits(h1 >> 6),
            blocks: Blocks::from_bits(h1 >> 4),
            channel_mode: ChannelMode::from_bits(h1 >> 2),
            alloc_method: AllocMethod::from_bits(h1 >> 1),
            subbands: Subbands::from_bits(h1),
            bitpool: input[2],
        };
        cfg.validate()?;
        let frame_len = cfg.frame_length();
        if input.len() < frame_len {
            return Err(SbcError::Truncated);
        }
        let frame = &input[..frame_len];
        let nch = cfg.channel_mode.channels();
        let nsb = cfg.subbands.count();
        let nblk = cfg.blocks.count();

        let mut r = BitReader::new(&frame[4..]);
        let mut join = [false; 8];
        if cfg.channel_mode == ChannelMode::JointStereo {
            for sb in 0..(nsb - 1) {
                join[sb] = r.read(1)? != 0;
            }
            let _ = r.read(1)?; // RFA bit
        }
        let mut scale_factor = [[0u8; 8]; 2];
        for ch in 0..nch {
            for sb in 0..nsb {
                scale_factor[ch][sb] = r.read(4)? as u8;
            }
        }

        // Verify CRC-8 before reconstructing audio.
        let mut crc = Crc8::new();
        crc.feed_bits(frame[1], 8);
        crc.feed_bits(frame[2], 8);
        if cfg.channel_mode == ChannelMode::JointStereo {
            for &j in &join[..nsb - 1] {
                crc.feed_bits(j as u8, 1);
            }
            crc.feed_bits(0, 1);
        }
        for ch in 0..nch {
            for sb in 0..nsb {
                crc.feed_bits(scale_factor[ch][sb], 4);
            }
        }
        if crc.finish() != frame[3] {
            return Err(SbcError::BadCrc);
        }

        let mut bits = [[0u8; 8]; 2];
        calculate_bit_allocation(cfg, &scale_factor, &mut bits);

        let mut sb_sample = [[[0.0f32; 8]; 16]; 2];
        for blk in 0..nblk {
            for ch in 0..nch {
                for sb in 0..nsb {
                    let nb = bits[ch][sb];
                    if nb > 0 {
                        let q = r.read(nb)? as f32;
                        let levels = ((1u32 << nb) - 1) as f32;
                        let sf = (1u32 << (scale_factor[ch][sb] as u32 + 1)) as f32;
                        sb_sample[ch][blk][sb] = ((q * 2.0 + 1.0) / levels - 1.0) * sf;
                    }
                }
            }
        }

        if cfg.channel_mode == ChannelMode::JointStereo {
            for sb in 0..(nsb - 1) {
                if join[sb] {
                    for blk in 0..nblk {
                        let m = sb_sample[0][blk][sb];
                        let s = sb_sample[1][blk][sb];
                        sb_sample[0][blk][sb] = m + s;
                        sb_sample[1][blk][sb] = m - s;
                    }
                }
            }
        }

        out.reserve(nblk * nsb * nch);
        for blk in 0..nblk {
            let mut ch_out = [[0.0f32; 8]; 2];
            for ch in 0..nch {
                if cfg.subbands == Subbands::S4 {
                    synthesize_4(&mut self.v4[ch], &self.t4, &sb_sample[ch][blk][..4], &mut ch_out[ch][..4]);
                } else {
                    synthesize_8(&mut self.v8[ch], &self.t8, &sb_sample[ch][blk][..8], &mut ch_out[ch][..8]);
                }
            }
            for s in 0..nsb {
                for ch in 0..nch {
                    out.push(ch_out[ch][s].round().clamp(-32768.0, 32767.0) as i16);
                }
            }
        }

        Ok((cfg, frame_len))
    }
}

fn compute_scale_factor(peak: f32) -> u8 {
    let mut sf = 0u8;
    while sf < 15 && peak > (1u32 << (sf as u32 + 1)) as f32 {
        sf += 1;
    }
    sf
}

/// Exact A2DP v1.3.2 Figure 12.5 Analysis Filter (4 subbands).
fn analyze_4(x: &mut [f32; 40], t: &FilterTables4, input: &[f32], out: &mut [f32]) {
    for i in (4..40).rev() {
        x[i] = x[i - 4];
    }
    for s in 0..4 {
        x[3 - s] = input[s];
    }
    let mut y = [0.0f32; 8];
    for i in 0..8 {
        let mut acc = 0.0f32;
        for k in 0..5 {
            acc += t.proto[i + k * 8] * x[i + k * 8];
        }
        y[i] = acc;
    }
    for i in 0..4 {
        let mut acc = 0.0f32;
        for k in 0..8 {
            acc += t.cos_ana[i][k] * y[k];
        }
        out[i] = acc;
    }
}

/// Exact A2DP v1.3.2 Figure 12.5 Analysis Filter (8 subbands).
fn analyze_8(x: &mut [f32; 80], t: &FilterTables8, input: &[f32], out: &mut [f32]) {
    for i in (8..80).rev() {
        x[i] = x[i - 8];
    }
    for s in 0..8 {
        x[7 - s] = input[s];
    }
    let mut y = [0.0f32; 16];
    for i in 0..16 {
        let mut acc = 0.0f32;
        for k in 0..5 {
            acc += t.proto[i + k * 16] * x[i + k * 16];
        }
        y[i] = acc;
    }
    for i in 0..8 {
        let mut acc = 0.0f32;
        for k in 0..16 {
            acc += t.cos_ana[i][k] * y[k];
        }
        out[i] = acc;
    }
}

/// Exact A2DP v1.3.2 Figure 12.3 Synthesis Filter (4 subbands, D[i] = -4 * C[i]).
fn synthesize_4(v: &mut [f32; 80], t: &FilterTables4, input: &[f32], out: &mut [f32]) {
    for i in (8..80).rev() {
        v[i] = v[i - 8];
    }
    for k in 0..8 {
        let mut acc = 0.0f32;
        for i in 0..4 {
            acc += t.cos_syn[k][i] * input[i];
        }
        v[k] = acc;
    }
    let mut u = [0.0f32; 40];
    for i in 0..5 {
        for j in 0..4 {
            u[i * 8 + j] = v[i * 16 + j];
            u[i * 8 + 4 + j] = v[i * 16 + 12 + j];
        }
    }
    for j in 0..4 {
        let mut acc = 0.0f32;
        for i in 0..10 {
            acc += u[j + 4 * i] * t.syn_win[j + 4 * i];
        }
        out[j] = acc;
    }
}

/// Exact A2DP v1.3.2 Figure 12.3 Synthesis Filter (8 subbands, D[i] = -8 * C[i]).
fn synthesize_8(v: &mut [f32; 160], t: &FilterTables8, input: &[f32], out: &mut [f32]) {
    for i in (16..160).rev() {
        v[i] = v[i - 16];
    }
    for k in 0..16 {
        let mut acc = 0.0f32;
        for i in 0..8 {
            acc += t.cos_syn[k][i] * input[i];
        }
        v[k] = acc;
    }
    let mut u = [0.0f32; 80];
    for i in 0..5 {
        for j in 0..8 {
            u[i * 16 + j] = v[i * 32 + j];
            u[i * 16 + 8 + j] = v[i * 32 + 24 + j];
        }
    }
    for j in 0..8 {
        let mut acc = 0.0f32;
        for i in 0..10 {
            acc += u[j + 8 * i] * t.syn_win[j + 8 * i];
        }
        out[j] = acc;
    }
}

/// Measure signal-to-noise ratio (dB) between `reference` and `decoded`, automatically
/// finding the best integer sample delay in `0..max_delay`.
pub fn best_snr_db(reference: &[i16], decoded: &[i16], channels: usize, max_delay: usize) -> (usize, f64) {
    let mut best_d = 0usize;
    let mut best_snr = f64::NEG_INFINITY;
    for d in 0..=max_delay {
        let d_off = d * channels;
        if d_off >= decoded.len() {
            break;
        }
        let n = reference.len().min(decoded.len() - d_off);
        if n < 256 {
            continue;
        }
        let mut sig = 0.0f64;
        let mut err = 0.0f64;
        // Skip initial transient so steady-state SNR is measured.
        let start = (128 * channels).min(n / 4);
        for i in start..n {
            let r = reference[i] as f64;
            let e = r - decoded[i + d_off] as f64;
            sig += r * r;
            err += e * e;
        }
        let snr = if err < 1e-12 { 120.0 } else { 10.0 * (sig / err).log10() };
        if snr > best_snr {
            best_snr = snr;
            best_d = d;
        }
    }
    (best_d, best_snr)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_pcm(rate: u32, channels: usize, frames: usize, freq: f64, amp: f64) -> Vec<i16> {
        let mut out = Vec::with_capacity(frames * channels);
        for i in 0..frames {
            let v = (2.0 * core::f64::consts::PI * freq * i as f64 / rate as f64).sin() * amp;
            let s = v.round().clamp(-32768.0, 32767.0) as i16;
            for _ in 0..channels {
                out.push(s);
            }
        }
        out
    }

    #[test]
    fn filterbank_only_and_perturbed_coeff() {
        let t4 = FilterTables4::new();
        let t8 = FilterTables8::new();
        let sig = sine_pcm(44_100, 1, 2048, 1000.0, 16384.0);

        // 4 subbands filter only.
        let mut x4 = [0.0f32; 40];
        let mut v4 = [0.0f32; 80];
        let mut dec4 = Vec::with_capacity(sig.len());
        for chunk in sig.chunks_exact(4) {
            let inp = [chunk[0] as f32, chunk[1] as f32, chunk[2] as f32, chunk[3] as f32];
            let mut sb = [0.0f32; 4];
            let mut out = [0.0f32; 4];
            analyze_4(&mut x4, &t4, &inp, &mut sb);
            synthesize_4(&mut v4, &t4, &sb, &mut out);
            for y in out { dec4.push(y.round().clamp(-32768.0, 32767.0) as i16); }
        }
        let (d4, snr4) = best_snr_db(&sig, &dec4, 1, 64);

        // 8 subbands filter only.
        let mut x8 = [0.0f32; 80];
        let mut v8 = [0.0f32; 160];
        let mut dec8 = Vec::with_capacity(sig.len());
        for chunk in sig.chunks_exact(8) {
            let mut inp = [0.0f32; 8];
            for i in 0..8 { inp[i] = chunk[i] as f32; }
            let mut sb = [0.0f32; 8];
            let mut out = [0.0f32; 8];
            analyze_8(&mut x8, &t8, &inp, &mut sb);
            synthesize_8(&mut v8, &t8, &sb, &mut out);
            for y in out { dec8.push(y.round().clamp(-32768.0, 32767.0) as i16); }
        }
        let (d8, snr8) = best_snr_db(&sig, &dec8, 1, 128);

        // Perturbed coefficient must visibly drop SNR.
        let mut bad_t8 = FilterTables8::new();
        bad_t8.proto[40] += 0.25;
        let mut x8b = [0.0f32; 80];
        let mut v8b = [0.0f32; 160];
        let mut dec8b = Vec::with_capacity(sig.len());
        for chunk in sig.chunks_exact(8) {
            let mut inp = [0.0f32; 8];
            for i in 0..8 { inp[i] = chunk[i] as f32; }
            let mut sb = [0.0f32; 8];
            let mut out = [0.0f32; 8];
            analyze_8(&mut x8b, &bad_t8, &inp, &mut sb);
            synthesize_8(&mut v8b, &bad_t8, &sb, &mut out);
            for y in out { dec8b.push(y.round().clamp(-32768.0, 32767.0) as i16); }
        }
        let (_, snr8_bad) = best_snr_db(&sig, &dec8b, 1, 128);

        println!("FILTER4 delay={d4} snr={snr4:.2} dB | FILTER8 delay={d8} snr={snr8:.2} dB | BAD8={snr8_bad:.2} dB");
        assert!(snr4 >= 61.0, "4sb filter SNR must be >= 61 dB, got {snr4:.2}");
        assert!(snr8 >= 64.0, "8sb filter SNR must be >= 64 dB, got {snr8:.2}");
        assert!(snr8_bad < snr8 - 20.0, "perturbed coefficient must drop SNR significantly");

        // T3 table: 4 and 8 subbands at 100 Hz, 1, 5, 10, 15 kHz, and white noise.
        let mut rng: u64 = 0x5EED_1234_ABCD_9876;
        let noise: Vec<i16> = (0..4096).map(|_| {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((rng >> 48) as i16) / 2
        }).collect();
        let cases: [(&str, Vec<i16>); 6] = [
            ("100Hz", sine_pcm(44_100, 1, 4096, 100.0, 16384.0)),
            ("1kHz", sine_pcm(44_100, 1, 4096, 1000.0, 16384.0)),
            ("5kHz", sine_pcm(44_100, 1, 4096, 5000.0, 16384.0)),
            ("10kHz", sine_pcm(44_100, 1, 4096, 10000.0, 16384.0)),
            ("15kHz", sine_pcm(44_100, 1, 4096, 15000.0, 16384.0)),
            ("noise", noise),
        ];
        for (label, s) in &cases {
            let mut xa = [0.0f32; 40];
            let mut va = [0.0f32; 80];
            let mut o4 = Vec::with_capacity(s.len());
            for c in s.chunks_exact(4) {
                let mut sb = [0.0f32; 4];
                let mut out = [0.0f32; 4];
                analyze_4(&mut xa, &t4, &[c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32], &mut sb);
                synthesize_4(&mut va, &t4, &sb, &mut out);
                for y in out { o4.push(y.round().clamp(-32768.0, 32767.0) as i16); }
            }
            let (d4t, r4) = best_snr_db(s, &o4, 1, 64);

            let mut xb = [0.0f32; 80];
            let mut vb = [0.0f32; 160];
            let mut o8 = Vec::with_capacity(s.len());
            for c in s.chunks_exact(8) {
                let mut inp = [0.0f32; 8];
                for i in 0..8 { inp[i] = c[i] as f32; }
                let mut sb = [0.0f32; 8];
                let mut out = [0.0f32; 8];
                analyze_8(&mut xb, &t8, &inp, &mut sb);
                synthesize_8(&mut vb, &t8, &sb, &mut out);
                for y in out { o8.push(y.round().clamp(-32768.0, 32767.0) as i16); }
            }
            let (d8t, r8) = best_snr_db(s, &o8, 1, 128);
            println!("T3 FILTER {label:5}: 4sb={r4:5.2} dB (d={d4t}) | 8sb={r8:5.2} dB (d={d8t})");
            assert!(r4 >= 61.0, "4sb {label} SNR {r4:.2} < 61 dB");
            assert!(r8 >= 64.0, "8sb {label} SNR {r8:.2} < 64 dB");
        }

        // Bitpool 53 end-to-end across the 5 tones.
        let hq = Config::high_quality_44100();
        for freq in [100.0, 1000.0, 5000.0, 10000.0, 15000.0] {
            let pcm = sine_pcm(44_100, 2, 4096, freq, 16384.0);
            let mut enc = Encoder::new(hq).unwrap();
            let mut dec = Decoder::new();
            let mut buf = [0u8; MAX_FRAME_LEN];
            let mut out = Vec::new();
            for c in pcm.chunks_exact(hq.pcm_len()) {
                let n = enc.encode_into(c, &mut buf).unwrap();
                let _ = dec.decode_frame(&buf[..n], &mut out).unwrap();
            }
            let (d, snr) = best_snr_db(&pcm, &out, 2, 128);
            println!("T3 BP53 {freq:6.0}Hz: {snr:5.2} dB (d={d})");
        }

        // Verify table symmetry/anti-symmetry property (Table 12.23 & 12.24).
        for i in 1..40 {
            assert!((t4.proto[i].abs() - t4.proto[40 - i].abs()).abs() < 1e-7);
        }
        for i in 1..80 {
            assert!((t8.proto[i].abs() - t8.proto[80 - i].abs()).abs() < 1e-7);
        }
        let sum4: f32 = t4.proto.iter().sum();
        let sum8: f32 = t8.proto.iter().sum();
        println!("T3 TABLE SUMS: proto4={sum4:.6} proto8={sum8:.6}");
    }

    #[test]
    fn high_quality_roundtrip_and_frame_length() {
        let cfg = Config::high_quality_44100();
        let mut enc = Encoder::new(cfg).unwrap();
        let mut dec = Decoder::new();
        let pcm = sine_pcm(44_100, 2, 4096, 1000.0, 16384.0);
        let mut buf = [0u8; MAX_FRAME_LEN];
        let mut decoded = Vec::new();
        let expected_len = cfg.frame_length();
        for chunk in pcm.chunks_exact(cfg.pcm_len()) {
            let n = enc.encode_into(chunk, &mut buf).unwrap();
            assert_eq!(n, expected_len);
            let (dcfg, used) = dec.decode_frame(&buf[..n], &mut decoded).unwrap();
            assert_eq!(dcfg, cfg);
            assert_eq!(used, n);
        }
        let (d, snr) = best_snr_db(&pcm, &decoded, 2, 160);
        println!("HQ 44.1kHz JS 8sb 16blk bp=53 len={expected_len} bitrate={} delay={d} snr={snr:.2} dB", cfg.bit_rate());
    }

    #[test]
    fn malformed_frames_never_panic() {
        let cfg = Config::high_quality_44100();
        let mut enc = Encoder::new(cfg).unwrap();
        let pcm = sine_pcm(44_100, 2, cfg.samples_per_channel(), 1000.0, 16384.0);
        let mut base = [0u8; MAX_FRAME_LEN];
        let n = enc.encode_into(&pcm, &mut base).unwrap();

        let mut dec = Decoder::new();
        let mut out = Vec::with_capacity(256);
        let mut work = [0u8; MAX_FRAME_LEN];
        let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut rejected = 0u64;
        // short by default, 1,000,000 with PHAI_FUZZ_ROUNDS
        let rounds: u64 = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
        for i in 0..rounds {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let len = if (i & 15) == 0 { (rng as usize) % (n + 1) } else { n };
            work[..n].copy_from_slice(&base[..n]);
            let pos = (rng as usize) % n;
            work[pos] ^= (1u8 << ((rng >> 8) & 7)) | (if pos == 0 { 0xFF } else { 0 });
            out.clear();
            if dec.decode_frame(&work[..len], &mut out).is_err() {
                rejected += 1;
            }
        }
        assert!(rejected > rounds / 10, "{rejected} of {rounds}");
    }

    #[test]
    fn all_combos_and_speed() {
        let rates = [SampleRate::Hz16000, SampleRate::Hz32000, SampleRate::Hz44100, SampleRate::Hz48000];
        let modes = [ChannelMode::Mono, ChannelMode::DualChannel, ChannelMode::Stereo, ChannelMode::JointStereo];
        let blocks_list = [Blocks::B4, Blocks::B8, Blocks::B12, Blocks::B16];
        let sbs = [Subbands::S4, Subbands::S8];
        let allocs = [AllocMethod::Loudness, AllocMethod::Snr];
        let mut buf = [0u8; MAX_FRAME_LEN];
        let mut count = 0usize;
        for &sr in &rates {
            for &m in &modes {
                for &bl in &blocks_list {
                    for &sb in &sbs {
                        for &al in &allocs {
                            let mut cfg = Config { sample_rate: sr, channel_mode: m, blocks: bl, subbands: sb, alloc_method: al, bitpool: 2 };
                            cfg.bitpool = cfg.max_bitpool();
                            let mut enc = Encoder::new(cfg).unwrap();
                            let mut dec = Decoder::new();
                            let pcm = sine_pcm(sr.hz(), m.channels(), cfg.samples_per_channel() * 2, 1000.0, 16384.0);
                            let mut decoded = Vec::new();
                            for chunk in pcm.chunks_exact(cfg.pcm_len()) {
                                let n = enc.encode_into(chunk, &mut buf).unwrap();
                                assert_eq!(n, cfg.frame_length());
                                let (dcfg, used) = dec.decode_frame(&buf[..n], &mut decoded).unwrap();
                                assert_eq!(dcfg, cfg);
                                assert_eq!(used, n);
                            }
                            count += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(count, 256);

        // Speed: seconds of 44.1kHz stereo audio encoded per wall-clock second (median of 5).
        let cfg = Config::high_quality_44100();
        let mut enc = Encoder::new(cfg).unwrap();
        let secs = if cfg!(debug_assertions) { 1usize } else { 10 };
        let pcm = sine_pcm(44_100, 2, 44_100 * secs, 1000.0, 16384.0);
        let mut ratios = [0.0f64; 5];
        for r in &mut ratios {
            let t0 = std::time::Instant::now();
            for chunk in pcm.chunks_exact(cfg.pcm_len()) {
                let _ = enc.encode_into(chunk, &mut buf).unwrap();
            }
            let elapsed = t0.elapsed().as_secs_f64();
            *r = secs as f64 / elapsed;
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("SBC all_combos={count}/256 PASS | encode speed median={:.1}x realtime (runs={:?})", ratios[2], ratios);
    }

    #[test]
    fn u1_quantizer_floor_silence_zero_and_noise_snr() {
        // 1. Silence produces exact 0 in every sample across all 256 combinations.
        let rates = [SampleRate::Hz16000, SampleRate::Hz32000, SampleRate::Hz44100, SampleRate::Hz48000];
        let modes = [ChannelMode::Mono, ChannelMode::DualChannel, ChannelMode::Stereo, ChannelMode::JointStereo];
        let blocks_list = [Blocks::B4, Blocks::B8, Blocks::B12, Blocks::B16];
        let sbs = [Subbands::S4, Subbands::S8];
        let allocs = [AllocMethod::Loudness, AllocMethod::Snr];
        let mut buf = [0u8; MAX_FRAME_LEN];
        for &sr in &rates {
            for &m in &modes {
                for &bl in &blocks_list {
                    for &sb in &sbs {
                        for &al in &allocs {
                            let mut cfg = Config { sample_rate: sr, channel_mode: m, blocks: bl, subbands: sb, alloc_method: al, bitpool: 2 };
                            cfg.bitpool = cfg.max_bitpool();
                            let mut enc = Encoder::new(cfg).unwrap();
                            let mut dec = Decoder::new();
                            let silence = vec![0i16; cfg.pcm_len()];
                            let mut out = Vec::new();
                            let n = enc.encode_into(&silence, &mut buf).unwrap();
                            let _ = dec.decode_frame(&buf[..n], &mut out).unwrap();
                            assert!(out.iter().all(|&s| s == 0), "silence non-zero for {cfg:?}");
                        }
                    }
                }
            }
        }
        // 2. Every q of every bit count 2..=16 round-trips identically through floor/midpoint.
        for nb in 2u8..=16 {
            let levels = ((1u32 << nb) - 1) as f32;
            let sf = 2.0f32;
            for q in 0..((1u32 << nb) - 1) {
                let rec = ((q as f32 * 2.0 + 1.0) / levels - 1.0) * sf;
                let q2 = ((rec / sf + 1.0) * 0.5 * levels).floor().clamp(0.0, levels - 1.0) as u32;
                assert_eq!(q, q2, "nb={nb} q={q} -> {q2}");
            }
        }
        // 3. White noise SNR at HQ 44.1 kHz JS 8sb 16blk bp=53 must be >= 10 dB
        // (10.12 measured with the remaining bits shared as 12.6.3.2 says)
        let cfg = Config::high_quality_44100();
        let mut enc = Encoder::new(cfg).unwrap();
        let mut dec = Decoder::new();
        let mut rng: u64 = 0xCAFE_BABE_1234_5678;
        let noise: Vec<i16> = (0..(44_100 * 2)).map(|_| {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((rng >> 48) as i16) / 2
        }).collect();
        let mut out = Vec::new();
        for c in noise.chunks_exact(cfg.pcm_len()) {
            let n = enc.encode_into(c, &mut buf).unwrap();
            let _ = dec.decode_frame(&buf[..n], &mut out).unwrap();
        }
        let (d, snr) = best_snr_db(&noise, &out, 2, 128);
        let peak = out.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        println!("U1 white_noise HQ bp=53: delay={d} snr={snr:.2} dB peak={peak}");
        assert!(snr >= 10.0, "white noise SNR {snr:.2} < 10 dB");
    }
}
