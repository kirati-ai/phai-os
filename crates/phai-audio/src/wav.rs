//! WAV, read from its specification: the RIFF container (Microsoft's "Multimedia Programming
//! Interface and Data Specifications 1.0", 1991: chunks of a four-letter id, a little-endian
//! length and a body padded to an even length) holding a WAVE form: its `fmt ` chunk
//! (WAVE_FORMAT_PCM 1, WAVE_FORMAT_IEEE_FLOAT 3, and WAVE_FORMAT_EXTENSIBLE 0xFFFE whose
//! SubFormat GUID names one of those two) and its `data` chunk. PCM of 8 bits is unsigned (128 is
//! silence); 16, 24 and 32 bits are signed; floats are 32 or 64 bits. Other chunks (`LIST`, `fact`,
//! `cue `) are stepped over. A `data` chunk that says it is longer than the file (a recording cut
//! off, or written as it streamed with 0xFFFFFFFF) is read as far as the file goes.

use crate::{Error, Sound};

/// How the samples are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coding {
    /// Whole numbers: 8 bits unsigned, more signed.
    Int,
    /// IEEE 754 floats, 32 or 64 bits.
    Float,
}

/// What a WAV file's `fmt ` chunk says, and where its samples are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub coding: Coding,
    pub rate: u32,
    pub channels: u32,
    /// Bits each sample takes in the file (8, 16, 24, 32, 64).
    pub bits: u32,
    /// Bytes a frame (a sample of every channel) takes.
    pub block: usize,
    /// Where the samples begin and end in the file (whole frames only).
    pub data: (usize, usize),
}

impl Info {
    /// Frames (a sample a channel) in the file.
    pub fn frames(&self) -> u64 {
        ((self.data.1 - self.data.0) / self.block.max(1)) as u64
    }
}

pub fn is_wav(b: &[u8]) -> bool {
    b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WAVE"
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, Error> {
    Ok(u16::from_le_bytes(b.get(at..at + 2).ok_or(Error::Short)?.try_into().map_err(|_| Error::Short)?))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(b.get(at..at + 4).ok_or(Error::Short)?.try_into().map_err(|_| Error::Short)?))
}

/// The chunks of a RIFF WAVE form, in order: (id, where the body begins, its length as far as the
/// file goes).
pub fn chunks(b: &[u8]) -> Vec<([u8; 4], usize, usize)> {
    let mut out = Vec::new();
    let mut at = 12;
    while at + 8 <= b.len() {
        let id = [b[at], b[at + 1], b[at + 2], b[at + 3]];
        let len = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        let body = at + 8;
        let len = len.min(b.len() - body);
        out.push((id, body, len));
        // bodies are padded to an even length; a huge length ends the walk at the file's end
        at = body.saturating_add(len).saturating_add(len & 1);
    }
    out
}

/// The `fmt ` and `data` chunks read.
pub fn info(b: &[u8]) -> Result<Info, Error> {
    if !is_wav(b) {
        return Err(Error::Bad("not WAV"));
    }
    let all = chunks(b);
    let &(_, f, flen) = all.iter().find(|c| &c.0 == b"fmt ").ok_or(Error::Bad("WAV without a fmt chunk"))?;
    if flen < 16 {
        return Err(Error::Short);
    }
    let mut tag = u16_at(b, f)?;
    let channels = u16_at(b, f + 2)? as u32;
    let rate = u32_at(b, f + 4)?;
    let block = u16_at(b, f + 12)? as usize;
    let bits = u16_at(b, f + 14)? as u32;
    if tag == 0xFFFE {
        // WAVE_FORMAT_EXTENSIBLE: the SubFormat GUID's first two bytes are the format's tag
        if flen < 40 {
            return Err(Error::Short);
        }
        tag = u16_at(b, f + 24)?;
    }
    let coding = match (tag, bits) {
        (1, 8 | 16 | 24 | 32) => Coding::Int,
        (3, 32 | 64) => Coding::Float,
        (1 | 3, _) => return Err(Error::Bad("WAV: a sample size not read here")),
        _ => return Err(Error::Bad("WAV: compressed (only PCM and float are read)")),
    };
    if channels == 0 || channels > 32 || rate == 0 || block != (bits as usize / 8) * channels as usize {
        return Err(Error::Bad("WAV: fmt chunk"));
    }
    let &(_, d, dlen) = all.iter().find(|c| &c.0 == b"data").ok_or(Error::Bad("WAV without a data chunk"))?;
    let whole = dlen - dlen % block;
    Ok(Info { coding, rate, channels, bits, block, data: (d, d + whole) })
}

/// Sample `i` (counted over every channel) as a float between -1 and 1.
pub fn sample(b: &[u8], info: &Info, i: usize) -> f32 {
    let size = info.bits as usize / 8;
    let at = info.data.0 + i * size;
    let Some(s) = b.get(at..at + size) else { return 0.0 };
    match (info.coding, size) {
        (Coding::Int, 1) => (s[0] as f32 - 128.0) / 128.0,
        (Coding::Int, 2) => i16::from_le_bytes([s[0], s[1]]) as f32 / 32_768.0,
        (Coding::Int, 3) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
        (Coding::Int, _) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
        (Coding::Float, 4) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
        (Coding::Float, _) => f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]) as f32,
    }
}

/// Decodes a PCM WAV file to its samples, channels interleaved, at the file's own bit depth (8
/// bits made signed, as FLAC has them). A float file is an error here: [`crate::stream`] reads it.
pub fn decode(b: &[u8]) -> Result<Sound, Error> {
    let info = info(b)?;
    if info.coding != Coding::Int {
        return Err(Error::Bad("WAV: float samples (read them with phai_audio::stream)"));
    }
    let size = info.bits as usize / 8;
    let samples = b[info.data.0..info.data.1]
        .chunks_exact(size)
        .map(|s| match size {
            1 => s[0] as i32 - 128,
            2 => i16::from_le_bytes([s[0], s[1]]) as i32,
            3 => i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8,
            _ => i32::from_le_bytes([s[0], s[1], s[2], s[3]]),
        })
        .collect();
    Ok(Sound { rate: info.rate, channels: info.channels, bits: info.bits, samples })
}
