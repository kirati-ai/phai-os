//! Streaming WebM writer (EBML RFC 8794, Matroska RFC 9559).
//!
//! - Writes Clusters as they arrive with an unknown-size Segment header, so even if the process
//!   is killed or power is lost mid-recording, every completed Cluster still plays.
//! - On a clean `finish()`, seeks back to patch the Segment size and Duration, and appends Cues
//!   (keyframe index) so seeking is instant in VLC and `phai-video::mkv`.

use std::io::{self, Seek, SeekFrom, Write};

// Element IDs (RFC 8794 / RFC 9559).
const ID_EBML: u32 = 0x1A45_DFA3;
const ID_EBML_VERSION: u32 = 0x4286;
const ID_EBML_READ_VERSION: u32 = 0x42F7;
const ID_EBML_MAX_ID_LEN: u32 = 0x42F2;
const ID_EBML_MAX_SIZE_LEN: u32 = 0x42F3;
const ID_DOCTYPE: u32 = 0x4282;
const ID_DOCTYPE_VERSION: u32 = 0x4287;
const ID_DOCTYPE_READ_VERSION: u32 = 0x4285;

const ID_SEGMENT: u32 = 0x1853_8067;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMESTAMP_SCALE: u32 = 0x2AD7_B1;
const ID_MUXING_APP: u32 = 0x4D80;
const ID_WRITING_APP: u32 = 0x5741;
const ID_DURATION: u32 = 0x4489;

const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_TRACK_UID: u32 = 0x73C5;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_CODEC_ID: u32 = 0x86;
const ID_CODEC_PRIVATE: u32 = 0x63A2;
const ID_VIDEO: u32 = 0xE0;
const ID_PIXEL_WIDTH: u32 = 0xB0;
const ID_PIXEL_HEIGHT: u32 = 0xBA;
const ID_AUDIO: u32 = 0xE1;
const ID_SAMPLING_FREQ: u32 = 0xB5;
const ID_CHANNELS: u32 = 0x9F;

const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_TIMESTAMP: u32 = 0xE7;
const ID_SIMPLE_BLOCK: u32 = 0xA3;

const ID_CUES: u32 = 0x1C53_BB6B;
const ID_CUE_POINT: u32 = 0xBB;
const ID_CUE_TIME: u32 = 0xB3;
const ID_CUE_TRACK_POSITIONS: u32 = 0xB7;
const ID_CUE_TRACK: u32 = 0xF7;
const ID_CUE_CLUSTER_POS: u32 = 0xF1;

const UNKNOWN_SIZE_8: [u8; 8] = [0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
const MAX_CLUSTER_MS: u64 = 2_000;

fn push_id(out: &mut Vec<u8>, id: u32) {
    if id <= 0xFF {
        out.push(id as u8);
    } else if id <= 0xFFFF {
        out.extend_from_slice(&(id as u16).to_be_bytes());
    } else if id <= 0xFF_FFFF {
        let b = id.to_be_bytes();
        out.extend_from_slice(&b[1..4]);
    } else {
        out.extend_from_slice(&id.to_be_bytes());
    }
}

fn push_vint_size(out: &mut Vec<u8>, size: u64) {
    if size < 0x7F {
        out.push(0x80 | size as u8);
    } else if size < 0x3FFF {
        out.extend_from_slice(&((0x4000u16 | size as u16).to_be_bytes()));
    } else if size < 0x1F_FFFF {
        let v = 0x20_0000u32 | size as u32;
        out.extend_from_slice(&v.to_be_bytes()[1..4]);
    } else if size < 0x0FFF_FFFF {
        let v = 0x1000_0000u32 | size as u32;
        out.extend_from_slice(&v.to_be_bytes());
    } else {
        let v = (0x01u64 << 56) | size;
        out.extend_from_slice(&v.to_be_bytes());
    }
}

fn push_uint(out: &mut Vec<u8>, id: u32, val: u64) {
    let be = val.to_be_bytes();
    let start = be.iter().position(|&b| b != 0).unwrap_or(7);
    let slice = &be[start..];
    push_id(out, id);
    push_vint_size(out, slice.len() as u64);
    out.extend_from_slice(slice);
}

fn push_f64(out: &mut Vec<u8>, id: u32, val: f64) {
    push_id(out, id);
    push_vint_size(out, 8);
    out.extend_from_slice(&val.to_be_bytes());
}

fn push_str(out: &mut Vec<u8>, id: u32, s: &str) {
    push_id(out, id);
    push_vint_size(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn push_bytes(out: &mut Vec<u8>, id: u32, b: &[u8]) {
    push_id(out, id);
    push_vint_size(out, b.len() as u64);
    out.extend_from_slice(b);
}

fn wrap(id: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 12);
    push_id(&mut out, id);
    push_vint_size(&mut out, body.len() as u64);
    out.extend_from_slice(body);
    out
}

#[derive(Debug, Clone)]
pub struct AudioConfig {
    pub sample_rate: f64,
    pub channels: u64,
    pub codec_private: Vec<u8>,
}

/// Streaming WebM muxer writing VP9 video (track 1) and optional Opus audio (track 2).
pub struct WebmWriter<W: Write + Seek> {
    out: W,
    seg_size_pos: u64,
    seg_data_start: u64,
    duration_pos: u64,
    cluster_start_ms: Option<u64>,
    cluster_file_pos: u64,
    cluster_buf: Vec<u8>,
    last_ms: u64,
    cues: Vec<(u64, u64)>, // (timestamp_ms, cluster_offset_from_seg_data)
    bytes_written: u64,
}

impl<W: Write + Seek> WebmWriter<W> {
    /// Creates a new WebM stream with VP9 video dimensions and optional Opus audio track.
    pub fn new(mut out: W, width: u32, height: u32, audio: Option<&AudioConfig>) -> io::Result<Self> {
        // EBML header.
        let mut ebml_body = Vec::new();
        push_uint(&mut ebml_body, ID_EBML_VERSION, 1);
        push_uint(&mut ebml_body, ID_EBML_READ_VERSION, 1);
        push_uint(&mut ebml_body, ID_EBML_MAX_ID_LEN, 4);
        push_uint(&mut ebml_body, ID_EBML_MAX_SIZE_LEN, 8);
        push_str(&mut ebml_body, ID_DOCTYPE, "webm");
        push_uint(&mut ebml_body, ID_DOCTYPE_VERSION, 4);
        push_uint(&mut ebml_body, ID_DOCTYPE_READ_VERSION, 2);
        let ebml = wrap(ID_EBML, &ebml_body);
        out.write_all(&ebml)?;

        // Segment header with 8-byte unknown size placeholder (patched on clean finish).
        let mut seg_hdr = Vec::new();
        push_id(&mut seg_hdr, ID_SEGMENT);
        out.write_all(&seg_hdr)?;
        let seg_size_pos = out.stream_position()?;
        out.write_all(&UNKNOWN_SIZE_8)?;
        let seg_data_start = out.stream_position()?;

        // Info element (with 8-byte Duration placeholder = 0.0 patched on clean finish).
        let mut info_body = Vec::new();
        push_uint(&mut info_body, ID_TIMESTAMP_SCALE, 1_000_000); // 1 ms ticks
        push_str(&mut info_body, ID_MUXING_APP, "phai-video-write");
        push_str(&mut info_body, ID_WRITING_APP, "phai-capture");
        let dur_rel = info_body.len() as u64;
        push_f64(&mut info_body, ID_DURATION, 0.0);
        let info = wrap(ID_INFO, &info_body);
        let info_hdr_len = info.len() - info_body.len();
        // Exact file offset of the 8-byte IEEE-754 float Duration value:
        // info_start + info_hdr_len + dur_rel + 2 (ID_DURATION) + 1 (size 0x88)
        let info_start = out.stream_position()?;
        let duration_pos = info_start + info_hdr_len as u64 + dur_rel + 3;
        out.write_all(&info)?;

        // Tracks element.
        let mut tracks_body = Vec::new();
        {
            let mut vbody = Vec::new();
            push_uint(&mut vbody, ID_PIXEL_WIDTH, u64::from(width));
            push_uint(&mut vbody, ID_PIXEL_HEIGHT, u64::from(height));
            let mut te = Vec::new();
            push_uint(&mut te, ID_TRACK_NUMBER, 1);
            push_uint(&mut te, ID_TRACK_UID, 1);
            push_uint(&mut te, ID_TRACK_TYPE, 1); // video
            push_str(&mut te, ID_CODEC_ID, "V_VP9");
            te.extend_from_slice(&wrap(ID_VIDEO, &vbody));
            tracks_body.extend_from_slice(&wrap(ID_TRACK_ENTRY, &te));
        }
        if let Some(a) = audio {
            let mut abody = Vec::new();
            push_f64(&mut abody, ID_SAMPLING_FREQ, a.sample_rate);
            push_uint(&mut abody, ID_CHANNELS, a.channels);
            let mut te = Vec::new();
            push_uint(&mut te, ID_TRACK_NUMBER, 2);
            push_uint(&mut te, ID_TRACK_UID, 2);
            push_uint(&mut te, ID_TRACK_TYPE, 2); // audio
            push_str(&mut te, ID_CODEC_ID, "A_OPUS");
            if !a.codec_private.is_empty() {
                push_bytes(&mut te, ID_CODEC_PRIVATE, &a.codec_private);
            }
            te.extend_from_slice(&wrap(ID_AUDIO, &abody));
            tracks_body.extend_from_slice(&wrap(ID_TRACK_ENTRY, &te));
        }
        let tracks = wrap(ID_TRACKS, &tracks_body);
        out.write_all(&tracks)?;
        let bytes_written = out.stream_position()?;

        Ok(Self {
            out,
            seg_size_pos,
            seg_data_start,
            duration_pos,
            cluster_start_ms: None,
            cluster_file_pos: 0,
            cluster_buf: Vec::new(),
            last_ms: 0,
            cues: Vec::new(),
            bytes_written,
        })
    }

    /// Total bytes written so far (including flushed clusters).
    pub fn bytes_written(&self) -> u64 {
        self.bytes_written + self.cluster_buf.len() as u64
    }

    /// Writes one VP9 video packet (`track 1`) at `timestamp_ms`.
    pub fn write_video(&mut self, timestamp_ms: u64, keyframe: bool, data: &[u8]) -> io::Result<()> {
        self.write_block(1, timestamp_ms, keyframe, data)
    }

    /// Writes one Opus audio packet (`track 2`) at `timestamp_ms`.
    pub fn write_audio(&mut self, timestamp_ms: u64, data: &[u8]) -> io::Result<()> {
        self.write_block(2, timestamp_ms, true, data)
    }

    fn flush_cluster(&mut self) -> io::Result<()> {
        if self.cluster_buf.is_empty() {
            return Ok(());
        }
        let wrapped = wrap(ID_CLUSTER, &self.cluster_buf);
        self.out.write_all(&wrapped)?;
        self.bytes_written += wrapped.len() as u64;
        self.cluster_buf.clear();
        self.cluster_start_ms = None;
        Ok(())
    }

    fn write_block(&mut self, track_num: u8, timestamp_ms: u64, keyframe: bool, data: &[u8]) -> io::Result<()> {
        let need_new = match self.cluster_start_ms {
            None => true,
            Some(start) => {
                (keyframe && track_num == 1 && !self.cluster_buf.is_empty())
                    || timestamp_ms.saturating_sub(start) >= MAX_CLUSTER_MS
            }
        };
        if need_new {
            self.flush_cluster()?;
            self.cluster_start_ms = Some(timestamp_ms);
            self.cluster_file_pos = self.out.stream_position()?;
            push_uint(&mut self.cluster_buf, ID_TIMESTAMP, timestamp_ms);
        }
        let start = self.cluster_start_ms.unwrap_or(timestamp_ms);
        let rel_ms = (timestamp_ms as i64 - start as i64).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
        if keyframe && track_num == 1 {
            let rel_off = self.cluster_file_pos.saturating_sub(self.seg_data_start);
            self.cues.push((timestamp_ms, rel_off));
        }
        let mut blk = Vec::with_capacity(4 + data.len());
        blk.push(0x80 | track_num); // track vint (1..126)
        blk.extend_from_slice(&rel_ms.to_be_bytes());
        blk.push(if keyframe { 0x80 } else { 0x00 }); // flags: keyframe bit
        blk.extend_from_slice(data);
        push_bytes(&mut self.cluster_buf, ID_SIMPLE_BLOCK, &blk);
        if timestamp_ms > self.last_ms {
            self.last_ms = timestamp_ms;
        }
        // Flush promptly on keyframes so even a sudden kill leaves playable clusters on disk.
        if keyframe && track_num == 1 {
            self.flush_cluster()?;
        }
        Ok(())
    }

    /// Cleanly finishes the file: flushes the last cluster, appends Cues, and patches Duration + Segment size.
    pub fn finish(mut self) -> io::Result<W> {
        self.flush_cluster()?;

        if !self.cues.is_empty() {
            let mut cues_body = Vec::new();
            for &(ts, pos) in &self.cues {
                let mut tp = Vec::new();
                push_uint(&mut tp, ID_CUE_TRACK, 1);
                push_uint(&mut tp, ID_CUE_CLUSTER_POS, pos);
                let mut cp = Vec::new();
                push_uint(&mut cp, ID_CUE_TIME, ts);
                cp.extend_from_slice(&wrap(ID_CUE_TRACK_POSITIONS, &tp));
                cues_body.extend_from_slice(&wrap(ID_CUE_POINT, &cp));
            }
            let cues = wrap(ID_CUES, &cues_body);
            self.out.write_all(&cues)?;
        }

        let end_pos = self.out.stream_position()?;
        let seg_size = end_pos.saturating_sub(self.seg_data_start);
        // Patch Segment size as 8-byte EBML vint.
        self.out.seek(SeekFrom::Start(self.seg_size_pos))?;
        let patched_size = ((0x01u64 << 56) | seg_size).to_be_bytes();
        self.out.write_all(&patched_size)?;
        // Patch Duration (float64 milliseconds).
        self.out.seek(SeekFrom::Start(self.duration_pos))?;
        self.out.write_all(&(self.last_ms as f64).to_be_bytes())?;
        self.out.seek(SeekFrom::Start(end_pos))?;
        self.out.flush()?;
        Ok(self.out)
    }
}
