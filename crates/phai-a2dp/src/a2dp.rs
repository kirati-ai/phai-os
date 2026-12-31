//! How sound goes to a Bluetooth speaker (A2DP 1.3.2): what SBC the two sides can both do and which is
//! chosen (4.3), and the media packets, an RTP header (RFC 3550; AVDTP 7.2) and a byte that counts the SBC
//! frames after it (A2DP 4.3.4). `Source` makes them; `Speaker`, the other end, is for tests.

use crate::sbc::{
    self, AllocMethod, Blocks, ChannelMode, Config, Decoder, Encoder, SampleRate, Subbands,
    MAX_FRAME_LEN,
};

/// A2DP Audio Source service class UUID (A2DP 5.3).
pub const UUID_AUDIO_SOURCE: u16 = 0x110A;
/// AVDTP protocol UUID and PSM (Assigned Numbers; A2DP 5.3).
pub const UUID_AVDTP: u16 = 0x0019;
pub const AVDTP_PSM: u16 = 0x0019;
/// L2CAP protocol UUID.
pub const UUID_L2CAP: u16 = 0x0100;
/// A payload type of RTP's dynamic range (96 to 127), as A2DP 4.3.3.2 asks.
pub const RTP_PAYLOAD_TYPE: u8 = 96;
/// RTP fixed header (12 bytes) + SBC payload header (1 byte).
pub const MEDIA_HEADER_LEN: usize = 13;

/// SBC media codec capability element (A2DP 4.3.2, 4 info bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SbcCaps {
    /// Bitmask: 0x80=16k, 0x40=32k, 0x20=44.1k, 0x10=48k.
    pub sample_rates: u8,
    /// Bitmask: 0x08=Mono, 0x04=DualChannel, 0x02=Stereo, 0x01=JointStereo.
    pub channel_modes: u8,
    /// Bitmask: 0x80=4, 0x40=8, 0x20=12, 0x10=16.
    pub blocks: u8,
    /// Bitmask: 0x08=4, 0x04=8.
    pub subbands: u8,
    /// Bitmask: 0x02=SNR, 0x01=Loudness.
    pub alloc_methods: u8,
    pub min_bitpool: u8,
    pub max_bitpool: u8,
}

impl SbcCaps {
    /// Full standard A2DP Source capabilities.
    pub const fn source_default() -> Self {
        Self {
            sample_rates: 0xF0,  // 16, 32, 44.1, 48 kHz
            channel_modes: 0x0F, // Mono, Dual, Stereo, JointStereo
            blocks: 0xF0,        // 4, 8, 12, 16
            subbands: 0x0C,      // 4, 8
            alloc_methods: 0x03, // SNR, Loudness
            min_bitpool: 2,
            max_bitpool: 53,
        }
    }

    /// Encode to the 4-byte A2DP SBC info element.
    pub fn to_bytes(self) -> [u8; 4] {
        [
            (self.sample_rates & 0xF0) | (self.channel_modes & 0x0F),
            (self.blocks & 0xF0) | (self.subbands & 0x0C) | (self.alloc_methods & 0x03),
            self.min_bitpool,
            self.max_bitpool,
        ]
    }

    /// One configuration, as a set of one (what Set Configuration carries).
    pub fn of(c: Config) -> Self {
        Self {
            sample_rates: 0x80 >> c.sample_rate as u8,
            channel_modes: 0x08 >> c.channel_mode as u8,
            blocks: 0x80 >> c.blocks as u8,
            subbands: 0x08 >> c.subbands as u8,
            alloc_methods: 0x01 << c.alloc_method as u8,
            min_bitpool: 2,
            max_bitpool: c.bitpool,
        }
    }

    /// The one configuration this is, when it names one of each and a bitpool that can be: a speaker that chooses for itself
    /// must say exactly what it wants.
    pub fn one(self) -> Option<Config> {
        let bits = [self.sample_rates, self.channel_modes, self.blocks, self.subbands, self.alloc_methods];
        if bits.iter().any(|b| b.count_ones() != 1) || self.min_bitpool > self.max_bitpool {
            return None;
        }
        let c = Config {
            sample_rate: SampleRate::from_bits(self.sample_rates.leading_zeros() as u8),
            channel_mode: ChannelMode::from_bits(self.channel_modes.leading_zeros() as u8 - 4),
            blocks: Blocks::from_bits(self.blocks.leading_zeros() as u8),
            subbands: Subbands::from_bits(self.subbands.leading_zeros() as u8 - 4),
            alloc_method: AllocMethod::from_bits(self.alloc_methods.trailing_zeros() as u8),
            bitpool: self.max_bitpool,
        };
        c.validate().ok().map(|()| c)
    }

    /// Decode from the 4-byte A2DP SBC info element.
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < 4 {
            return None;
        }
        Some(Self {
            sample_rates: b[0] & 0xF0,
            channel_modes: b[0] & 0x0F,
            blocks: b[1] & 0xF0,
            subbands: b[1] & 0x0C,
            alloc_methods: b[1] & 0x03,
            min_bitpool: b[2],
            max_bitpool: b[3],
        })
    }
}

/// Select the highest-quality mutually supported SBC configuration.
/// Returns a **Thai** error string if the speaker offers no compatible SBC configuration.
pub fn select_config(local: SbcCaps, remote: Option<SbcCaps>) -> Result<Config, &'static str> {
    let Some(remote) = remote else {
        return Err("ลำโพงนี้ไม่รองรับเสียงแบบ SBC");
    };
    let sr_mask = local.sample_rates & remote.sample_rates;
    // 48 kHz first: the desktop mixes at 48, so nothing is resampled on the way
    let sample_rate = if (sr_mask & 0x10) != 0 {
        SampleRate::Hz48000
    } else if (sr_mask & 0x20) != 0 {
        SampleRate::Hz44100
    } else if (sr_mask & 0x40) != 0 {
        SampleRate::Hz32000
    } else if (sr_mask & 0x80) != 0 {
        SampleRate::Hz16000
    } else {
        return Err("ความถี่เสียงของลำโพงไม่ตรงกัน");
    };

    let ch_mask = local.channel_modes & remote.channel_modes;
    let channel_mode = if (ch_mask & 0x01) != 0 {
        ChannelMode::JointStereo
    } else if (ch_mask & 0x02) != 0 {
        ChannelMode::Stereo
    } else if (ch_mask & 0x04) != 0 {
        ChannelMode::DualChannel
    } else if (ch_mask & 0x08) != 0 {
        ChannelMode::Mono
    } else {
        return Err("โหมดช่องเสียงของลำโพงไม่ตรงกัน");
    };

    let blk_mask = local.blocks & remote.blocks;
    let blocks = if (blk_mask & 0x10) != 0 {
        Blocks::B16
    } else if (blk_mask & 0x20) != 0 {
        Blocks::B12
    } else if (blk_mask & 0x40) != 0 {
        Blocks::B8
    } else if (blk_mask & 0x80) != 0 {
        Blocks::B4
    } else {
        return Err("จำนวนบล็อก SBC ของลำโพงไม่ตรงกัน");
    };

    let sb_mask = local.subbands & remote.subbands;
    let subbands = if (sb_mask & 0x04) != 0 {
        Subbands::S8
    } else if (sb_mask & 0x08) != 0 {
        Subbands::S4
    } else {
        return Err("จำนวนย่านความถี่ SBC ของลำโพงไม่ตรงกัน");
    };

    let alloc_mask = local.alloc_methods & remote.alloc_methods;
    let alloc_method = if (alloc_mask & 0x01) != 0 {
        AllocMethod::Loudness
    } else if (alloc_mask & 0x02) != 0 {
        AllocMethod::Snr
    } else {
        return Err("วิธีจัดสรรบิต SBC ของลำโพงไม่ตรงกัน");
    };

    let min_bp = local.min_bitpool.max(remote.min_bitpool).max(2);
    let max_bp = local.max_bitpool.min(remote.max_bitpool).min(250);
    if min_bp > max_bp {
        return Err("ช่วง bitpool ของลำโพงไม่รองรับ");
    }

    let mut cfg = Config {
        sample_rate,
        channel_mode,
        blocks,
        subbands,
        alloc_method,
        bitpool: max_bp,
    };
    // no more than the standard's High Quality (Table 4.7): more of the radio's time is asked for than is heard
    let high = match (cfg.channel_mode.channels(), sample_rate) {
        (1, _) => 31,
        (_, SampleRate::Hz48000) => 51,
        _ => 53,
    };
    // each channel on its own takes half of what two together do
    let high = if channel_mode == ChannelMode::DualChannel { high / 2 + 1 } else { high };
    cfg.bitpool = max_bp.min(high).max(min_bp).min(cfg.max_bitpool());
    if cfg.bitpool < min_bp {
        return Err("ช่วง bitpool ของลำโพงไม่รองรับ");
    }
    Ok(cfg)
}

/// Write an RTP header (RFC 3550) + SBC payload header (A2DP 4.3.4).
pub fn write_media_header(out: &mut [u8], seq: u16, timestamp: u32, ssrc: u32, frame_count: u8) {
    out[0] = 0x80; // V=2, P=0, X=0, CC=0
    out[1] = RTP_PAYLOAD_TYPE & 0x7F;
    out[2..4].copy_from_slice(&seq.to_be_bytes());
    out[4..8].copy_from_slice(&timestamp.to_be_bytes());
    out[8..12].copy_from_slice(&ssrc.to_be_bytes());
    out[12] = frame_count & 0x0F; // F=0, S=0, L=0, num_frames
}

/// Parse an RTP + SBC media packet header. Returns `(seq, timestamp, frame_count, payload)`.
pub fn parse_media_packet(pkt: &[u8]) -> Option<(u16, u32, u8, &[u8])> {
    if pkt.len() < MEDIA_HEADER_LEN || (pkt[0] >> 6) != 2 {
        return None;
    }
    let seq = u16::from_be_bytes([pkt[2], pkt[3]]);
    let ts = u32::from_be_bytes([pkt[4], pkt[5], pkt[6], pkt[7]]);
    let frame_count = pkt[12] & 0x0F;
    Some((seq, ts, frame_count, &pkt[MEDIA_HEADER_LEN..]))
}

/// Big-endian SDP record bytes for an A2DP Audio Source (A2DP v1.3.2 Section 5.3).
/// Matches the wire representation decoded by `phai_bluetooth::sdp::decode`.
pub fn sdp_source_record() -> Vec<u8> {
    // Sequence of attribute ID (uint16) + value pairs:
    // 0x0001 ServiceClassIDList: Seq [UUID16(0x110A)]
    // 0x0004 ProtocolDescriptorList: Seq [Seq [UUID16(0x0100), Uint16(0x0019)], Seq [UUID16(0x0019), Uint16(0x0103)]]
    // 0x0009 BluetoothProfileDescriptorList: Seq [Seq [UUID16(0x110D), Uint16(0x0103)]]
    let mut body = Vec::new();
    // 0x0001: uint16
    body.extend_from_slice(&[0x09, 0x00, 0x01]);
    // Seq (3 bytes): UUID16 0x110A (Audio Source)
    body.extend_from_slice(&[0x35, 0x03, 0x19, 0x11, 0x0A]);
    // 0x0004: uint16
    body.extend_from_slice(&[0x09, 0x00, 0x04]);
    // Seq (16 bytes): [Seq(6), Seq(6)]
    body.extend_from_slice(&[
        0x35, 0x10,
        0x35, 0x06, 0x19, 0x01, 0x00, 0x09, 0x00, 0x19,
        0x35, 0x06, 0x19, 0x00, 0x19, 0x09, 0x01, 0x03,
    ]);
    // 0x0009: uint16
    body.extend_from_slice(&[0x09, 0x00, 0x09]);
    // Seq (8 bytes): [Seq(6): UUID16(0x110D A2DP), Uint16(0x0103 v1.3)]
    body.extend_from_slice(&[
        0x35, 0x08,
        0x35, 0x06, 0x19, 0x11, 0x0D, 0x09, 0x01, 0x03,
    ]);
    let mut rec = Vec::with_capacity(2 + body.len());
    rec.push(0x35);
    rec.push(body.len() as u8);
    rec.extend_from_slice(&body);
    rec
}

/// The sound made into media packets: SBC frames, as many as the speaker's MTU takes, after an RTP header. Whoever
/// gives it the sound keeps the time.
pub struct Source {
    cfg: Config,
    enc: Encoder,
    pub mtu: usize,
    seq: u16,
    timestamp: u32,
    ssrc: u32,
    frames_per_packet: usize,
    frame_buf: [u8; MAX_FRAME_LEN],
}

impl Source {
    pub fn new(cfg: Config, mtu: usize, ssrc: u32) -> Result<Self, sbc::SbcError> {
        let enc = Encoder::new(cfg)?;
        let flen = cfg.frame_length();
        let avail = mtu.saturating_sub(MEDIA_HEADER_LEN);
        let frames_per_packet = (avail / flen).clamp(1, 15);
        Ok(Self {
            cfg,
            enc,
            mtu,
            seq: 0,
            timestamp: 0,
            ssrc,
            frames_per_packet,
            frame_buf: [0u8; MAX_FRAME_LEN],
        })
    }

    pub fn config(&self) -> Config {
        self.cfg
    }

    pub fn frames_per_packet(&self) -> usize {
        self.frames_per_packet
    }

    /// Pack up to `frames_per_packet` whole SBC frames into `out` with **zero heap allocations**.
    /// Any partial trailing frame is zero-padded (never thrown away).
    pub fn build_packet_into(&mut self, pcm: &[i16], out: &mut [u8]) -> usize {
        let flen = self.cfg.frame_length();
        let pcm_per_frame = self.cfg.pcm_len();
        let mut off = MEDIA_HEADER_LEN;
        let mut pad = [0i16; 256]; // max pcm_per_frame = 16 * 8 * 2 = 256

        for i in 0..self.frames_per_packet {
            let start = i * pcm_per_frame;
            let frame_pcm: &[i16] = if start + pcm_per_frame <= pcm.len() {
                &pcm[start..start + pcm_per_frame]
            } else if start < pcm.len() {
                let rem = pcm.len() - start;
                pad[..rem].copy_from_slice(&pcm[start..]);
                pad[rem..pcm_per_frame].fill(0);
                &pad[..pcm_per_frame]
            } else {
                pad[..pcm_per_frame].fill(0);
                &pad[..pcm_per_frame]
            };
            let n = self.enc.encode_into(frame_pcm, &mut self.frame_buf).unwrap();
            out[off..off + n].copy_from_slice(&self.frame_buf[..n]);
            off += n;
        }
        debug_assert!(off <= MEDIA_HEADER_LEN + self.frames_per_packet * flen);
        write_media_header(out, self.seq, self.timestamp, self.ssrc, self.frames_per_packet as u8);
        self.seq = self.seq.wrapping_add(1);
        self.timestamp = self
            .timestamp
            .wrapping_add((self.frames_per_packet * self.cfg.samples_per_channel()) as u32);
        off
    }

    /// Pack up to `frames_per_packet` whole SBC frames into a newly allocated RTP/A2DP media packet.
    /// For zero-allocation playback loops, use [`Source::build_packet_into`].
    pub fn build_packet(&mut self, pcm: &[i16]) -> Vec<u8> {
        let flen = self.cfg.frame_length();
        let mut pkt = vec![0u8; MEDIA_HEADER_LEN + self.frames_per_packet * flen];
        let used = self.build_packet_into(pcm, &mut pkt);
        pkt.truncate(used);
        pkt
    }
}

/// In-memory A2DP Speaker receiver for loopback verification and `examples/speaker.rs`.
pub struct Speaker {
    dec: Decoder,
    pub last_seq: Option<u16>,
    pub gaps: u64,
    pub packets: u64,
}

impl Default for Speaker {
    fn default() -> Self {
        Self::new()
    }
}

impl Speaker {
    pub fn new() -> Self {
        Self {
            dec: Decoder::new(),
            last_seq: None,
            gaps: 0,
            packets: 0,
        }
    }

    pub fn feed_packet(&mut self, pkt: &[u8], out_pcm: &mut Vec<i16>) -> Option<u8> {
        let (seq, _ts, count, mut payload) = parse_media_packet(pkt)?;
        if let Some(prev) = self.last_seq {
            let expected = prev.wrapping_add(1);
            if seq != expected {
                self.gaps += 1;
            }
        }
        self.last_seq = Some(seq);
        self.packets += 1;
        for _ in 0..count {
            match self.dec.decode_frame(payload, out_pcm) {
                Ok((_, used)) => payload = &payload[used..],
                Err(_) => return None,
            }
        }
        Some(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_negotiation_edge_cases() {
        let local = SbcCaps::source_default();
        // No SBC -> Thai message.
        assert_eq!(select_config(local, None), Err("ลำโพงนี้ไม่รองรับเสียงแบบ SBC"));
        // 48 kHz only, mono only, a bitpool up to 25 (less than the standard's 31 for one channel).
        let remote = SbcCaps {
            sample_rates: 0x10,
            channel_modes: 0x08,
            blocks: 0x10,
            subbands: 0x04,
            alloc_methods: 0x01,
            min_bitpool: 2,
            max_bitpool: 25,
        };
        let cfg = select_config(local, Some(remote)).unwrap();
        assert_eq!(cfg.sample_rate, SampleRate::Hz48000);
        assert_eq!(cfg.channel_mode, ChannelMode::Mono);
        assert_eq!(cfg.bitpool, 25);
    }

    #[test]
    fn a_configuration_is_a_set_of_one() {
        for v in 0..=0xffffu16 {
            let [a, b] = v.to_be_bytes();
            let caps = SbcCaps::from_bytes(&[a, b, 2, 40]).unwrap();
            if let Some(c) = caps.one() {
                assert_eq!(SbcCaps::of(c).to_bytes(), [a, b, 2, 40]);
            }
        }
        // A2DP 4.3.2's bits by hand: 44.1 kHz, joint stereo; 16 blocks, 8 subbands, loudness
        assert_eq!(SbcCaps::of(Config::high_quality_44100()).to_bytes(), [0x21, 0x15, 2, 53]);
        assert_eq!(SbcCaps::source_default().one(), None, "a choice, not a configuration");
    }

    #[test]
    fn a_speaker_that_can_do_all_gets_the_desktops_own_rate() {
        let all = SbcCaps { max_bitpool: 250, ..SbcCaps::source_default() };
        let c = select_config(SbcCaps::source_default(), Some(all)).unwrap();
        assert_eq!((c.sample_rate, c.channel_mode, c.bitpool, c.frame_length()), (SampleRate::Hz48000, ChannelMode::JointStereo, 51, 115), "Table 4.7");
        let old = select_config(SbcCaps::source_default(), Some(SbcCaps { sample_rates: 0x20, ..all })).unwrap();
        assert_eq!((old.sample_rate, old.bitpool, old.frame_length()), (SampleRate::Hz44100, 53, 119), "Table 4.7");
    }

    #[test]
    fn source_to_speaker_at_mtus_335_672_1021() {
        let cfg = Config::high_quality_44100();
        for mtu in [335usize, 672, 1021] {
            let mut src = Source::new(cfg, mtu, 0x1234_5678).unwrap();
            let mut spk = Speaker::new();
            let pcm_chunk = vec![0i16; src.frames_per_packet() * cfg.pcm_len()];
            let mut decoded = Vec::new();
            // a minute of sound each, or four seconds of it in a debug build (seconds of work instead of a minute)
            let total_samples = 44_100 * if cfg!(debug_assertions) { 4 } else { 60 };
            let mut sent_samples = 0usize;
            while sent_samples < total_samples {
                let pkt = src.build_packet(&pcm_chunk);
                assert!(pkt.len() <= mtu);
                spk.feed_packet(&pkt, &mut decoded).unwrap();
                decoded.clear();
                sent_samples += src.frames_per_packet() * cfg.samples_per_channel();
            }
            assert_eq!(spk.gaps, 0);
        }
    }

    #[test]
    fn source_reconfigured_10000_times() {
        let cfgs = [
            Config::high_quality_44100(),
            Config { sample_rate: SampleRate::Hz48000, channel_mode: ChannelMode::Stereo, blocks: Blocks::B16, subbands: Subbands::S8, alloc_method: AllocMethod::Snr, bitpool: 35 },
            Config { sample_rate: SampleRate::Hz16000, channel_mode: ChannelMode::Mono, blocks: Blocks::B4, subbands: Subbands::S4, alloc_method: AllocMethod::Loudness, bitpool: 19 },
        ];
        for i in 0..10_000usize {
            let cfg = cfgs[i % cfgs.len()];
            let mut src = Source::new(cfg, 672, i as u32).unwrap();
            let silence = vec![0i16; src.frames_per_packet() * cfg.pcm_len()];
            let pkt = src.build_packet(&silence);
            assert!(pkt.len() <= 672);
        }
    }

    #[test]
    fn u2_partial_tail_preserved_every_length_1_to_2000() {
        let cfg = Config::high_quality_44100();
        let mut pkt_buf = [0u8; 672];
        for len_frames in (1..=2000usize).step_by(37) {
            let mut pcm = Vec::with_capacity(len_frames * 2);
            for i in 0..len_frames {
                let s = ((2.0 * core::f64::consts::PI * 1000.0 * i as f64 / 44_100.0).sin() * 16384.0) as i16;
                pcm.push(s);
                pcm.push(s);
            }
            let mut src = Source::new(cfg, 672, 1).unwrap();
            let mut spk = Speaker::new();
            let mut decoded = Vec::new();
            let chunk_len = src.frames_per_packet() * cfg.pcm_len();
            for chunk in pcm.chunks(chunk_len) {
                let n = src.build_packet_into(chunk, &mut pkt_buf);
                assert!(n <= 672);
                spk.feed_packet(&pkt_buf[..n], &mut decoded).unwrap();
            }
            // Extra tail frame so the filterbank delay of 73 samples flushes out.
            let zeros = vec![0i16; chunk_len];
            let n = src.build_packet_into(&zeros, &mut pkt_buf);
            spk.feed_packet(&pkt_buf[..n], &mut decoded).unwrap();
            assert!(decoded.len() >= (len_frames + 73) * 2);
            if len_frames >= 512 {
                let end = (len_frames - 128) * 2;
                let (d, snr) = crate::sbc::best_snr_db(&pcm[..end], &decoded, 2, 128);
                assert_eq!(d, 73, "len={len_frames} expected delay 73, got {d}");
                assert!(snr >= 60.0, "len={len_frames} snr={snr:.2} dB < 60");
            }
        }
    }
}
