//! Opus (RFC 6716, with RFC 8251's corrections): packets (the TOC byte, frame packing codes 0-3
//! with padding, VBR and CBR, and the self-delimited framing of Appendix B), the decoder that
//! runs SILK, CELT or both (hybrid), with the redundant CELT frames and the cross-fades of mode
//! switches (4.5), multistream packets (RFC 7845 5.1.1), and Ogg Opus files (`ogg_opus`).
//! Output is always 48 kHz.

use crate::celt::{celt_window, Celt};
use crate::opus_range::Range;
use crate::silk::Silk;
use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Silk,
    Hybrid,
    Celt,
}

/// Audio bandwidth: narrow, medium, wide, super-wide, full (4, 6, 8, 12, 20 kHz).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bandwidth {
    Narrow,
    Medium,
    Wide,
    SuperWide,
    Full,
}

/// What a TOC byte says (3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Toc {
    pub mode: Mode,
    pub bandwidth: Bandwidth,
    /// Samples a frame at 48 kHz.
    pub frame_size: usize,
    pub stereo: bool,
    pub code: u8,
}

impl Toc {
    pub fn read(b: u8) -> Toc {
        let config = b >> 3;
        let (mode, bandwidth, frame_size) = match config {
            0..=11 => (Mode::Silk, [Bandwidth::Narrow, Bandwidth::Medium, Bandwidth::Wide][config as usize / 4], [480, 960, 1920, 2880][config as usize % 4]),
            12..=15 => (Mode::Hybrid, if config < 14 { Bandwidth::SuperWide } else { Bandwidth::Full }, [480, 960][config as usize % 2]),
            _ => (Mode::Celt, [Bandwidth::Narrow, Bandwidth::Wide, Bandwidth::SuperWide, Bandwidth::Full][(config as usize - 16) / 4], [120, 240, 480, 960][config as usize % 4]),
        };
        Toc { mode, bandwidth, frame_size, stereo: b & 4 != 0, code: b & 3 }
    }
}

/// A packet's frames (3.2), and how many bytes it took (for self-delimited ones, Appendix B).
pub struct Packet<'a> {
    pub toc: Toc,
    pub frames: Vec<&'a [u8]>,
    pub len: usize,
}

fn parse_size(b: &[u8]) -> Result<(usize, usize), Error> {
    let first = *b.first().ok_or(Error::Short)? as usize;
    if first < 252 {
        Ok((first, 1))
    } else {
        let second = *b.get(1).ok_or(Error::Short)? as usize;
        Ok((second * 4 + first, 2))
    }
}

/// The frames of a packet (3.2, the rules R1-R7 kept); `self_delimited` for all but the last
/// stream of a multistream packet.
pub fn parse_packet(data: &[u8], self_delimited: bool) -> Result<Packet<'_>, Error> {
    let toc_byte = *data.first().ok_or(Error::Bad("Opus: an empty packet"))?;
    let toc = Toc::read(toc_byte);
    let mut pos = 1usize;
    let mut len = data.len() - 1;
    let mut sizes: Vec<usize> = Vec::new();
    let mut cbr = false;
    let mut pad = 0usize;
    let last_size;
    match toc.code {
        0 => {
            sizes.push(0);
            last_size = len;
        }
        1 => {
            cbr = true;
            sizes.extend([0, 0]);
            if !self_delimited && len % 2 == 1 {
                return Err(Error::Bad("Opus: code 1 with an odd length"));
            }
            last_size = len / 2;
        }
        2 => {
            let (s, n) = parse_size(&data[pos..])?;
            len -= n;
            pos += n;
            if s > len {
                return Err(Error::Bad("Opus: a frame longer than its packet"));
            }
            sizes.extend([s, 0]);
            last_size = len - s;
        }
        _ => {
            let ch = *data.get(pos).ok_or(Error::Short)?;
            pos += 1;
            len -= 1;
            let count = (ch & 63) as usize;
            if count == 0 || count * toc.frame_size > 5760 {
                return Err(Error::Bad("Opus: a frame count of 0 or more than 120 ms"));
            }
            if ch & 0x40 != 0 {
                loop {
                    let p = *data.get(pos).ok_or(Error::Short)? as usize;
                    pos += 1;
                    len = len.checked_sub(1).ok_or(Error::Short)?;
                    let add = if p == 255 { 254 } else { p };
                    len = len.checked_sub(add).ok_or(Error::Bad("Opus: padding longer than the packet"))?;
                    pad += add;
                    if p != 255 {
                        break;
                    }
                }
            }
            if ch & 0x80 != 0 {
                let mut rest = len;
                for _ in 0..count - 1 {
                    let (s, n) = parse_size(data.get(pos..).unwrap_or(&[]))?;
                    pos += n;
                    len = len.checked_sub(n).ok_or(Error::Short)?;
                    rest = rest.checked_sub(n + s).ok_or(Error::Bad("Opus: frames longer than their packet"))?;
                    sizes.push(s);
                }
                sizes.push(0);
                last_size = rest;
            } else {
                cbr = true;
                sizes.resize(count, 0);
                if !self_delimited && len % count != 0 {
                    return Err(Error::Bad("Opus: CBR frames that do not divide the packet"));
                }
                last_size = len / count;
            }
        }
    }
    let count = sizes.len();
    if self_delimited {
        let (s, n) = parse_size(data.get(pos..).unwrap_or(&[]))?;
        len = len.checked_sub(n).ok_or(Error::Short)?;
        pos += n;
        if s > len {
            return Err(Error::Bad("Opus: a frame longer than its packet"));
        }
        if cbr {
            if s * count > len {
                return Err(Error::Bad("Opus: CBR frames longer than their packet"));
            }
            sizes.iter_mut().for_each(|x| *x = s);
        } else {
            if n + s > last_size {
                return Err(Error::Bad("Opus: the last frame longer than its packet"));
            }
            sizes[count - 1] = s;
        }
    } else {
        if last_size > 1275 {
            return Err(Error::Bad("Opus: a frame of more than 1275 bytes"));
        }
        if cbr {
            sizes.iter_mut().for_each(|x| *x = last_size);
        } else {
            sizes[count - 1] = last_size;
        }
    }
    let mut frames = Vec::with_capacity(count);
    for s in sizes {
        if s > 1275 {
            return Err(Error::Bad("Opus: a frame of more than 1275 bytes"));
        }
        let f = data.get(pos..pos + s).ok_or(Error::Short)?;
        frames.push(f);
        pos += s;
    }
    Ok(Packet { toc, frames, len: pos + pad })
}

/// Samples (48 kHz) a packet holds, from its first bytes only.
pub fn packet_samples(data: &[u8]) -> Option<usize> {
    let toc = Toc::read(*data.first()?);
    let n = match toc.code {
        0 => 1,
        1 | 2 => 2,
        _ => (*data.get(1)? & 63) as usize,
    };
    Some(n * toc.frame_size)
}

/// One Opus stream's decoder (4): SILK, CELT, and what joins them.
pub struct Decoder {
    pub channels: usize,
    silk: Silk,
    celt: Celt,
    prev_mode: Option<Mode>,
    prev_redundancy: bool,
    last_size: usize,
    /// The range decoder's final state after the last frame (4.1.5's `rng`, xored with the
    /// redundant frame's): an encoder writes the same value, so it checks a decoder bit for bit
    /// (0 after a lost or empty frame).
    pub final_range: u32,
}

const F20: usize = 960;
const F5: usize = 240;
const F2_5: usize = 120;

impl Decoder {
    pub fn new(channels: usize) -> Decoder {
        let channels = channels.clamp(1, 2);
        Decoder { channels, silk: Silk::new(channels), celt: Celt::new(channels), prev_mode: None, prev_redundancy: false, last_size: 960, final_range: 0 }
    }

    pub fn reset(&mut self) {
        *self = Decoder::new(self.channels);
    }

    /// A packet decoded (None, or a packet of one byte: lost, concealed for the last packet's
    /// length): 48 kHz samples in int16 scale, channels interleaved.
    pub fn decode(&mut self, packet: Option<&[u8]>) -> Result<Vec<f32>, Error> {
        let Some(data) = packet.filter(|d| !d.is_empty()) else {
            let n = self.last_size;
            self.final_range = 0;
            return Ok(self.conceal(n));
        };
        let p = parse_packet(data, false)?;
        self.decode_parsed(&p)
    }

    /// The frames of a parsed packet decoded one after another.
    pub fn decode_parsed(&mut self, p: &Packet) -> Result<Vec<f32>, Error> {
        let sc = if p.toc.stereo { 2 } else { 1 };
        let mut out = Vec::with_capacity(p.frames.len() * p.toc.frame_size * self.channels);
        for f in &p.frames {
            if f.len() <= 1 {
                self.final_range = 0;
                out.extend(self.conceal(p.toc.frame_size));
            } else {
                out.extend(self.decode_frame(f, p.toc, sc));
            }
        }
        self.last_size = p.frames.len() * p.toc.frame_size;
        Ok(out)
    }

    /// Lost audio: the CELT state fades out (a SILK frame lost is silence; Phai's simple
    /// concealment, the RFC leaves it open).
    fn conceal(&mut self, n: usize) -> Vec<f32> {
        let c = self.channels;
        let mut out = vec![0f32; n * c];
        if matches!(self.prev_mode, Some(Mode::Celt) | Some(Mode::Hybrid)) {
            let mut at = 0;
            while at < n {
                let step = [960, 480, 240, 120].into_iter().find(|s| *s <= n - at).unwrap_or(n - at);
                if step < 120 {
                    break;
                }
                self.celt.lost(step, &mut out[at * c..(at + step) * c], false);
                at += step;
            }
        }
        out
    }

    fn smooth_fade(in1: &[f32], in2: &[f32], out: &mut [f32], overlap: usize, c: usize) {
        let w = celt_window();
        for i in 0..overlap {
            let g = w[i] * w[i];
            for ch in 0..c {
                let k = i * c + ch;
                if k < out.len() && k < in1.len() && k < in2.len() {
                    out[k] = g * in2[k] + (1.0 - g) * in1[k];
                }
            }
        }
    }

    /// One frame (opus_decode_frame's work, 4.5).
    fn decode_frame(&mut self, d: &[u8], toc: Toc, sc: usize) -> Vec<f32> {
        let c = self.channels;
        let mode = toc.mode;
        let frame_size = toc.frame_size;
        let audiosize = frame_size;
        let mut pcm = vec![0f32; frame_size * c];
        let mut transition = false;
        let mut pcm_transition: Option<Vec<f32>> = None;
        if let Some(prev) = self.prev_mode {
            if (mode == Mode::Celt && prev != Mode::Celt && !self.prev_redundancy) || (mode != Mode::Celt && prev == Mode::Celt) {
                transition = true;
                if mode == Mode::Celt {
                    pcm_transition = Some(self.conceal(F5.min(audiosize)));
                }
            }
        }
        let mut rd = Range::new(d);
        let mut len = d.len();
        if mode != Mode::Celt {
            if self.prev_mode == Some(Mode::Celt) {
                self.silk.reset();
            }
            let payload_ms = (audiosize / 48).max(10);
            let fs_hz = if mode == Mode::Silk {
                match toc.bandwidth {
                    Bandwidth::Narrow => 8000,
                    Bandwidth::Medium => 12000,
                    _ => 16000,
                }
            } else {
                16000
            };
            let mut silk_out = Vec::with_capacity(frame_size * c);
            let mut first = true;
            while silk_out.len() < frame_size * c {
                let before = silk_out.len();
                self.silk.decode(&mut rd, first, payload_ms, fs_hz, sc, &mut silk_out);
                first = false;
                if silk_out.len() == before {
                    break;
                }
            }
            for (o, s) in pcm.iter_mut().zip(&silk_out) {
                *o = *s;
            }
        }
        let mut redundancy = false;
        let mut celt_to_silk = false;
        let mut redundancy_bytes = 0usize;
        if mode != Mode::Celt && rd.tell() + 17 + 20 * (mode == Mode::Hybrid) as i32 <= 8 * len as i32 {
            redundancy = if mode == Mode::Hybrid { rd.bit_logp(12) } else { true };
            if redundancy {
                celt_to_silk = rd.bit_logp(1);
                redundancy_bytes = if mode == Mode::Hybrid { rd.uint(256) as usize + 2 } else { len.saturating_sub(((rd.tell() + 7) >> 3) as usize) };
                if redundancy_bytes > len || (len - redundancy_bytes) as i32 * 8 < rd.tell() {
                    redundancy = false;
                    redundancy_bytes = 0;
                    len = 0;
                } else {
                    len -= redundancy_bytes;
                }
                rd.shrink(d.len() - len);
            }
        }
        let start_band = if mode != Mode::Celt { 17 } else { 0 };
        if redundancy {
            transition = false;
        }
        if transition && mode != Mode::Celt {
            pcm_transition = Some(self.conceal(F5.min(audiosize)));
        }
        self.celt.end = match toc.bandwidth {
            Bandwidth::Narrow => 13,
            Bandwidth::Medium | Bandwidth::Wide => 17,
            Bandwidth::SuperWide => 19,
            Bandwidth::Full => 21,
        };
        let red = &d[len..(len + redundancy_bytes).min(d.len())];
        let mut redundant_audio = vec![0f32; F5 * c];
        let mut redundant_rng = 0u32;
        if redundancy && celt_to_silk {
            self.celt.start = 0;
            let mut r2 = Range::new(red);
            self.celt.decode(&mut r2, F5, sc, &mut redundant_audio, false);
            redundant_rng = r2.rng();
        }
        self.celt.start = start_band;
        if mode != Mode::Silk {
            let celt_frame = F20.min(frame_size);
            if Some(mode) != self.prev_mode && self.prev_mode.is_some() && !self.prev_redundancy {
                self.celt.reset();
                self.celt.start = start_band;
            }
            // With no bytes left for it (len 0 after the redundancy check above) CELT conceals
            // its part, as the reference decoder does: Range's storage is then 0 and
            // Celt::decode takes its lost path, adding onto SILK's samples in hybrid.
            self.celt.decode(&mut rd, celt_frame, sc, &mut pcm[..celt_frame * c], mode != Mode::Celt);
        } else if self.prev_mode == Some(Mode::Hybrid) && !(redundancy && celt_to_silk && self.prev_redundancy) {
            // a hybrid frame's CELT part fades out through a silent frame
            self.celt.start = 0;
            let silence = [0xFFu8, 0xFF];
            let mut r3 = Range::new(&silence);
            self.celt.decode(&mut r3, F2_5, sc, &mut pcm[..F2_5 * c], true);
        }
        if redundancy && !celt_to_silk {
            self.celt.reset();
            self.celt.start = 0;
            let mut r2 = Range::new(red);
            self.celt.decode(&mut r2, F5, sc, &mut redundant_audio, false);
            redundant_rng = r2.rng();
            let at = c * (frame_size - F2_5);
            let tail: Vec<f32> = pcm[at..].to_vec();
            Self::smooth_fade(&tail, &redundant_audio[c * F2_5..], &mut pcm[at..], F2_5, c);
        }
        if redundancy && celt_to_silk && (self.prev_mode != Some(Mode::Silk) || self.prev_redundancy) {
            pcm[..F2_5 * c].copy_from_slice(&redundant_audio[..F2_5 * c]);
            let cur: Vec<f32> = pcm[c * F2_5..].to_vec();
            Self::smooth_fade(&redundant_audio[c * F2_5..], &cur, &mut pcm[c * F2_5..], F2_5, c);
        }
        if transition {
            if let Some(t) = pcm_transition {
                if audiosize >= F5 {
                    pcm[..c * F2_5].copy_from_slice(&t[..c * F2_5]);
                    let cur: Vec<f32> = pcm[c * F2_5..].to_vec();
                    Self::smooth_fade(&t[c * F2_5..], &cur, &mut pcm[c * F2_5..], F2_5, c);
                } else {
                    let cur = pcm.clone();
                    Self::smooth_fade(&t, &cur, &mut pcm, F2_5, c);
                }
            }
        }
        self.final_range = if len <= 1 { 0 } else { rd.rng() ^ redundant_rng };
        self.prev_mode = Some(mode);
        self.prev_redundancy = redundancy && !celt_to_silk;
        pcm
    }
}

/// A multistream decoder (RFC 7845 5.1.1): `streams` Opus streams, the first `coupled` of them
/// stereo, and for each output channel the decoded channel it takes (255: silence).
pub struct MultiStream {
    pub channels: usize,
    decs: Vec<Decoder>,
    coupled: usize,
    mapping: Vec<u8>,
}

impl MultiStream {
    pub fn new(channels: usize, streams: usize, coupled: usize, mapping: &[u8]) -> Result<MultiStream, Error> {
        if streams == 0 || coupled > streams || channels == 0 || mapping.len() != channels || streams + coupled > 255 {
            return Err(Error::Bad("Opus: a channel mapping that does not add up"));
        }
        if mapping.iter().any(|&m| m != 255 && m as usize >= streams + coupled) {
            return Err(Error::Bad("Opus: a channel mapped to no stream"));
        }
        let decs = (0..streams).map(|s| Decoder::new(if s < coupled { 2 } else { 1 })).collect();
        Ok(MultiStream { channels, decs, coupled, mapping: mapping.to_vec() })
    }

    pub fn reset(&mut self) {
        self.decs.iter_mut().for_each(|d| d.reset());
    }

    /// One Ogg packet: samples (48 kHz, int16 scale) for every channel, interleaved.
    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<f32>, Error> {
        let n = self.decs.len();
        let mut outs: Vec<Vec<f32>> = Vec::with_capacity(n);
        let mut at = 0usize;
        for s in 0..n {
            let rest = data.get(at..).unwrap_or(&[]);
            if rest.is_empty() {
                outs.push(self.decs[s].decode(None)?);
                continue;
            }
            let p = parse_packet(rest, s + 1 < n)?;
            at += p.len;
            outs.push(self.decs[s].decode_parsed(&p)?);
        }
        let frames = outs[0].len() / self.decs[0].channels;
        for (s, o) in outs.iter().enumerate() {
            if o.len() / self.decs[s].channels != frames {
                return Err(Error::Bad("Opus: streams of different lengths in one packet"));
            }
        }
        let ch = self.channels;
        let mut out = vec![0f32; frames * ch];
        for (k, &m) in self.mapping.iter().enumerate() {
            if m == 255 {
                continue;
            }
            let m = m as usize;
            let (s, sub) = if m < 2 * self.coupled { (m / 2, m % 2) } else { (m - self.coupled, 0) };
            let dc = self.decs[s].channels;
            let src = &outs[s];
            for f in 0..frames {
                out[f * ch + k] = src[f * dc + sub];
            }
        }
        Ok(out)
    }
}
