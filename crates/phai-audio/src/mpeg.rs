//! MPEG audio streams (MP3, and MP2 and MP1), read from ISO/IEC 11172-3 and 13818-3: frame
//! headers (2.4.1.3, 2.4.2.3; MPEG-2.5's lower rates by their version bits 00), the CRC
//! (2.4.3.1), and around the frames what files carry: ID3v2 tags at the start (several, their
//! footers, one appended at the end), ID3v1, APEv2 and Lyrics3v2 at the end, junk between frames,
//! the Xing/Info header with its frame count and table of contents, LAME's tag after it (the
//! encoder's delay and padding, for gapless playback), and Fraunhofer's VBRI header.
//!
//! [`Reader`] decodes a stream a frame at a time, in [`crate::stream`]'s shape: the bytes are the
//! caller's, given to each call. It never holds more than one frame's sound, the bit reservoir
//! (511 bytes) and a seek index of at most [`INDEX_MOST`] places, however long the file.
//!
//! What it does when things are not as they should be:
//! - A frame is believed when another of the same stream follows it (or the data ends with it),
//!   where it is expected; elsewhere (junk, a damaged header) the next place where one frame
//!   follows another is looked for, byte by byte, and the bit reservoir is forgotten.
//! - Free format (bitrate index 0): a frame's length is where the next header of its stream is.
//! - A frame whose data cannot be right, or whose CRC does not match, is silence (see
//!   [`crate::mp3`]); [`Reader::damaged`] counts them. If no CRC in the first frames matches, the
//!   encoder wrote them wrong and they are no longer checked.
//! - The sampling rate or channels changing in the middle (songs joined): the stream's own (its
//!   first frame's) are kept; other channels are mixed or copied, another rate is resampled
//!   (linearly).
//! - A Xing/VBRI count that cannot be (frames too small or too large for the bytes there, its
//!   byte count far from the file's: a file cut short or joined) is not believed: the length is
//!   then by bitrate (constant) or by counting the frames.
//! - A file cut in the middle of a frame ends at the last whole one.

use crate::mp2::Layer12;
use crate::mp3::{Layer3, Outcome};
use crate::Error;

/// Which MPEG.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    Mpeg1,
    Mpeg2,
    /// MPEG-2.5: Fraunhofer's extension to 11.025, 12 and 8 kHz.
    Mpeg25,
}

/// An MPEG audio frame's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: Version,
    /// 1, 2 or 3.
    pub layer: u8,
    /// A CRC-16 follows the header.
    pub crc: bool,
    /// kbit/s; 0: free format.
    pub bitrate: u32,
    /// Samples a second.
    pub rate: u32,
    pub padding: bool,
    /// 0 stereo, 1 joint stereo, 2 dual channel, 3 mono.
    pub mode: u8,
    pub mode_ext: u8,
    pub emphasis: u8,
}

const KBPS: [[u32; 15]; 5] = [
    [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
    [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
    [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
    [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

/// The frame header at `at`, if one is there (the sync word, and no reserved value).
pub fn header(b: &[u8], at: usize) -> Option<Header> {
    let h = b.get(at..at.checked_add(4)?)?;
    if h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = match (h[1] >> 3) & 3 {
        3 => Version::Mpeg1,
        2 => Version::Mpeg2,
        0 => Version::Mpeg25,
        _ => return None,
    };
    let layer = match (h[1] >> 1) & 3 {
        3 => 1,
        2 => 2,
        1 => 3,
        _ => return None,
    };
    let bi = (h[2] >> 4) as usize;
    let ri = ((h[2] >> 2) & 3) as usize;
    let emphasis = h[3] & 3;
    if bi == 15 || ri == 3 || emphasis == 2 {
        return None;
    }
    let table = match (version, layer) {
        (Version::Mpeg1, l) => l as usize - 1,
        (_, 1) => 3,
        _ => 4,
    };
    let rate = crate::mp3_tables::RATES[ri + 3 * version_index(version)];
    Some(Header {
        version,
        layer,
        crc: h[1] & 1 == 0,
        bitrate: KBPS[table][bi],
        rate,
        padding: (h[2] >> 1) & 1 == 1,
        mode: h[3] >> 6,
        mode_ext: (h[3] >> 4) & 3,
        emphasis,
    })
}

fn version_index(v: Version) -> usize {
    match v {
        Version::Mpeg1 => 0,
        Version::Mpeg2 => 1,
        Version::Mpeg25 => 2,
    }
}

impl Header {
    pub fn channels(&self) -> u32 {
        if self.mode == 3 {
            1
        } else {
            2
        }
    }

    /// Samples (a channel) a frame holds.
    pub fn samples(&self) -> u32 {
        match (self.layer, self.version) {
            (1, _) => 384,
            (2, _) | (3, Version::Mpeg1) => 1152,
            _ => 576,
        }
    }

    /// Bytes a slot takes (Layer I's are four).
    pub fn slot(&self) -> usize {
        if self.layer == 1 {
            4
        } else {
            1
        }
    }

    /// The frame's length in bytes, its header included; None in free format.
    pub fn len(&self) -> Option<usize> {
        (self.bitrate > 0).then(|| self.len_at(self.bitrate))
    }

    fn len_at(&self, kbps: u32) -> usize {
        let pad = if self.padding { 1 } else { 0 };
        let per = (self.samples() / 8 / self.slot() as u32) as u64;
        ((per * kbps as u64 * 1000 / self.rate as u64) as usize + pad) * self.slot()
    }

    /// The shortest and longest frame its version and layer can have (free format up to 640
    /// kbit/s).
    pub fn len_range(&self) -> (usize, usize) {
        let h = Header { padding: false, ..*self };
        (h.len_at(KBPS[if self.version == Version::Mpeg1 { self.layer as usize - 1 } else if self.layer == 1 { 3 } else { 4 }][1]), h.len_at(640) + 4)
    }

    /// Bytes of Layer III's side information.
    pub fn side_len(&self) -> usize {
        match (self.version == Version::Mpeg1, self.mode == 3) {
            (true, true) => 17,
            (true, false) => 32,
            (false, true) => 9,
            (false, false) => 17,
        }
    }

    /// Which of the nine sampling rates (MPEG-1's three, MPEG-2's, MPEG-2.5's).
    pub fn rate_index(&self) -> usize {
        crate::mp3_tables::RATES.iter().position(|&r| r == self.rate).unwrap_or(0)
    }

    /// Whether `o` belongs to the same stream (version, layer and rate; the rest may change
    /// from frame to frame).
    pub fn same_stream(&self, o: &Header) -> bool {
        self.version == o.version && self.layer == o.layer && self.rate == o.rate
    }
}

/// CRC-16 as MPEG audio uses it (2.4.3.1: x^16 + x^15 + x^2 + 1, from all ones), over `bits`
/// bits of `b`.
pub fn crc16(b: &[u8], bits: usize, mut crc: u16) -> u16 {
    for i in 0..bits {
        let bit = (b.get(i / 8).copied().unwrap_or(0) >> (7 - i % 8)) & 1;
        let top = (crc >> 15) as u8 & 1;
        crc <<= 1;
        if top ^ bit == 1 {
            crc ^= 0x8005;
        }
    }
    crc
}

/// The CRC over a frame's header's last two bytes and `bits` bits after the CRC word, and
/// whether it is the one the frame carries.
pub(crate) fn crc_matches(frame: &[u8], bits: usize) -> bool {
    if frame.len() < 6 {
        return false;
    }
    let crc = crc16(&frame[2..4], 16, 0xFFFF);
    let crc = crc16(&frame[6..], bits, crc);
    crc == u16::from_be_bytes([frame[4], frame[5]])
}

/// Where the ID3v2 tags at the start end (0: none). A tag's size says where; several may follow
/// one another; one saying it is longer than the file ends at the file's end.
pub fn id3v2_end(b: &[u8]) -> usize {
    let mut at = 0;
    while let Some(len) = id3v2_len(b, at) {
        at = at.saturating_add(len).min(b.len());
    }
    at
}

/// An ID3v2 tag's whole length at `at` (header, body and footer), if one begins there.
fn id3v2_len(b: &[u8], at: usize) -> Option<usize> {
    let h = b.get(at..at.checked_add(10)?)?;
    if &h[..3] != b"ID3" || h[3] == 0xFF || h[4] == 0xFF || h[6..10].iter().any(|&c| c & 0x80 != 0) {
        return None;
    }
    let size = h[6..10].iter().fold(0usize, |a, &c| a << 7 | c as usize);
    let footer = if h[3] >= 4 && h[5] & 0x10 != 0 { 10 } else { 0 };
    Some(10 + size + footer)
}

/// Where the sound is in `b`: after the ID3v2 tags at the start, before the tags at the end
/// (ID3v1 and its "TAG+", APEv2, Lyrics3v2, an ID3v2 with a footer), in whatever order.
pub fn audio_span(b: &[u8]) -> (usize, usize) {
    let start = id3v2_end(b);
    let mut end = b.len();
    loop {
        let t = &b[start.min(end)..end];
        let n = t.len();
        if n >= 128 && &t[n - 128..n - 125] == b"TAG" {
            end -= 128;
            // the extended tag before it
            if n >= 128 + 227 && &t[n - 355..n - 351] == b"TAG+" {
                end -= 227;
            }
        } else if n >= 32 && &t[n - 32..n - 24] == b"APETAGEX" {
            let size = u32::from_le_bytes([t[n - 20], t[n - 19], t[n - 18], t[n - 17]]) as usize;
            let flags = u32::from_le_bytes([t[n - 12], t[n - 11], t[n - 10], t[n - 9]]);
            let whole = size.saturating_add(if flags & 0x8000_0000 != 0 { 32 } else { 0 }).max(32);
            // a size longer than what is there: only the footer is sure
            end -= if whole <= n { whole } else { 32 };
        } else if n >= 15 && &t[n - 9..] == b"LYRICS200" {
            let digits = &t[n - 15..n - 9];
            let size = std::str::from_utf8(digits).ok().and_then(|s| s.parse::<usize>().ok());
            match size {
                Some(s) if s + 15 <= n => end -= s + 15,
                _ => end -= 15,
            }
        } else if n >= 10 && &t[n - 10..n - 7] == b"3DI" && t[n - 4..].iter().all(|&c| c & 0x80 == 0) {
            let size = t[n - 4..].iter().fold(0usize, |a, &c| a << 7 | c as usize);
            end -= (size + 20).min(n);
        } else {
            break;
        }
    }
    (start.min(end), end)
}

/// The length of the frame at `at` with header `h`: its own, or in free format the distance to
/// the next frame of its stream (whose own next must follow it, or the data end).
fn frame_len(b: &[u8], end: usize, at: usize, h: &Header) -> Option<usize> {
    if let Some(l) = h.len() {
        return Some(l);
    }
    let pad = if h.padding { h.slot() } else { 0 };
    let (low, high) = h.len_range();
    for d in low.max(8)..=high.max(low) {
        let p = at + d;
        if p + 4 > end {
            return None;
        }
        let Some(n) = header(&b[..end], p) else { continue };
        if !(n.same_stream(h) && n.bitrate == 0) {
            continue;
        }
        let base = d.checked_sub(pad)?;
        let next = p + base + if n.padding { n.slot() } else { 0 };
        if next == end || header(&b[..end], next).is_some_and(|m| m.same_stream(h)) {
            return Some(d);
        }
    }
    None
}

/// What the first frame's Xing, Info or VBRI header says.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// Xing (variable bitrate), Info (LAME's, constant) or VBRI (Fraunhofer's).
    pub kind: &'static str,
    /// Frames after this one.
    pub frames: Option<u32>,
    /// Bytes of the stream (this frame's included).
    pub bytes: Option<u32>,
    /// Xing's table of contents: for each percent of the time, where in the stream (of 256).
    pub toc: Option<[u8; 100]>,
    /// VBRI's table: bytes of each run of `vbri_per` frames.
    pub vbri: Vec<u32>,
    pub vbri_per: u32,
    /// LAME's tag: the encoder's delay and padding (samples), for gapless playback.
    pub gapless: Option<(u32, u32)>,
}

/// The Xing/Info header (after the side information) or VBRI header (32 bytes after the
/// header) in the Layer III frame at `at`.
pub fn info_frame(b: &[u8], at: usize, h: &Header) -> Option<Info> {
    if h.layer != 3 {
        return None;
    }
    let len = frame_len(b, b.len(), at, h).unwrap_or(b.len() - at);
    let f = b.get(at..at + len.min(b.len() - at))?;
    let be = |p: usize| -> Option<u32> { f.get(p..p + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])) };
    for x in [4 + h.side_len(), 6 + h.side_len()] {
        let Some(tag) = f.get(x..x + 4) else { continue };
        if tag != b"Xing" && tag != b"Info" {
            continue;
        }
        let flags = be(x + 4)?;
        let mut p = x + 8;
        let mut info = Info { kind: if tag == b"Xing" { "Xing" } else { "Info" }, frames: None, bytes: None, toc: None, vbri: Vec::new(), vbri_per: 0, gapless: None };
        if flags & 1 != 0 {
            info.frames = be(p);
            p += 4;
        }
        if flags & 2 != 0 {
            info.bytes = be(p);
            p += 4;
        }
        if flags & 4 != 0 {
            if let Some(t) = f.get(p..p + 100) {
                let mut toc = [0u8; 100];
                toc.copy_from_slice(t);
                // a table that goes back is no table
                if toc.windows(2).all(|w| w[0] <= w[1]) {
                    info.toc = Some(toc);
                }
            }
            p += 100;
        }
        if flags & 8 != 0 {
            p += 4;
        }
        // LAME's tag (and the same from libavcodec): the delay and padding 21 bytes in
        if let Some(enc) = f.get(p..p + 4) {
            if matches!(enc, b"LAME" | b"Lavc" | b"Lavf" | b"L3.9") {
                if let Some(d) = f.get(p + 21..p + 24) {
                    let delay = (d[0] as u32) << 4 | (d[1] as u32) >> 4;
                    let padding = ((d[1] & 15) as u32) << 8 | d[2] as u32;
                    info.gapless = Some((delay, padding));
                }
            }
        }
        return Some(info);
    }
    if f.get(36..40) == Some(b"VBRI") {
        let be16 = |p: usize| -> Option<u32> { f.get(p..p + 2).map(|x| u16::from_be_bytes([x[0], x[1]]) as u32) };
        let bytes = be(46)?;
        let frames = be(50)?;
        let entries = be16(54)? as usize;
        let scale = be16(56)?;
        let size = be16(58)? as usize;
        let per = be16(60)?;
        let mut vbri = Vec::new();
        if (1..=4).contains(&size) && per > 0 {
            for k in 0..entries {
                let Some(e) = f.get(62 + k * size..62 + (k + 1) * size) else { break };
                vbri.push(e.iter().fold(0u32, |a, &c| a << 8 | c as u32).saturating_mul(scale));
            }
        }
        return Some(Info { kind: "VBRI", frames: Some(frames), bytes: Some(bytes), toc: None, vbri, vbri_per: per, gapless: None });
    }
    None
}

/// Whether `b` is an MPEG audio stream: an ID3v2 tag at its start (whatever follows, unless
/// another format read here), or frames: two in a row at its start, or three in a row within
/// its first 64 KiB.
pub fn is_mpeg(b: &[u8]) -> bool {
    let s = id3v2_end(b);
    if s > 0 {
        let rest = &b[s..];
        return !(rest.starts_with(b"fLaC") || rest.starts_with(b"OggS") || rest.starts_with(b"RIFF"));
    }
    if chain(b, 0, 2) {
        return true;
    }
    (1..b.len().min(64 << 10)).any(|p| b[p] == 0xFF && chain(b, p, 3))
}

/// What the head of a stream says of it, for a program that reads only the start of a file (a
/// music library reading thousands): the first frame, where it is, and the length.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub header: Header,
    /// Where the first frame is in the bytes given.
    pub at: usize,
    /// Seconds of sound: by the Xing, Info or VBRI count (LAME's delay and padding taken off),
    /// else by the bitrate and the stream's bytes (free format: 0).
    pub seconds: f64,
    /// Its Xing, Info or VBRI header.
    pub info: Option<Info>,
}

/// The first frame in `b` (the bytes after any ID3v2 tag; a few KiB are enough) that another of
/// its stream follows, or that the bytes given end in (failing that, the first header that can
/// be one), and the length it says the stream has; `stream_bytes` is the stream's size (the
/// file's without its tags).
pub fn head(b: &[u8], stream_bytes: u64) -> Option<Head> {
    let followed = |p: usize| {
        b[p] == 0xFF
            && header(b, p).is_some_and(|h| match frame_len(b, b.len(), p, &h) {
                Some(len) => p + len + 4 > b.len() || header(b, p + len).is_some_and(|n| n.same_stream(&h)),
                None => false,
            })
    };
    let at = (0..b.len().saturating_sub(3)).find(|&p| followed(p)).or_else(|| (0..b.len().saturating_sub(3)).find(|&p| b[p] == 0xFF && header(b, p).is_some()))?;
    let header = header(b, at)?;
    let info = info_frame(b, at, &header);
    let spf = header.samples() as u64;
    let counted = info.as_ref().and_then(|i| i.frames).filter(|&n| n > 0).map(|n| {
        let all = n as u64 * spf;
        let cut = info.as_ref().and_then(|i| i.gapless).map_or(0, |(d, p)| d as u64 + p as u64);
        all.saturating_sub(cut) as f64 / header.rate as f64
    });
    let seconds = match counted {
        Some(s) => s,
        None if header.bitrate > 0 => stream_bytes.saturating_sub(at as u64) as f64 * 8.0 / (header.bitrate as f64 * 1000.0),
        None => 0.0,
    };
    Some(Head { header, at, seconds, info })
}

/// `n` frames of one stream in a row from `at` (the data may end after the last whole one).
fn chain(b: &[u8], mut at: usize, n: usize) -> bool {
    let mut first: Option<Header> = None;
    for k in 0..n {
        if k > 0 && at == b.len() {
            return true;
        }
        let Some(h) = header(b, at) else { return false };
        if first.is_some_and(|f| !f.same_stream(&h)) {
            return false;
        }
        first = Some(h);
        let Some(len) = frame_len(b, b.len(), at, &h) else { return false };
        if at + len > b.len() {
            return false;
        }
        at += len;
    }
    true
}

/// How many bytes of junk may stand between one frame and the next when a frame is looked for
/// (a frame counts as found when another of its stream begins within this after it).
pub(crate) const JUNK_MOST: usize = 64;

/// The most places the seek index keeps: past it, every other is dropped and the step doubled,
/// so a ten-hour file's index is as small as a song's.
pub const INDEX_MOST: usize = 1024;

/// Frames' places, every `step`-th frame: where a jump by counting frames starts.
#[derive(Debug, Clone)]
pub(crate) struct Index {
    points: Vec<(u64, usize)>,
    step: u64,
}

impl Index {
    pub(crate) fn new() -> Index {
        Index { points: Vec::new(), step: 1 }
    }

    pub(crate) fn add(&mut self, no: u64, at: usize) {
        if no % self.step != 0 || self.points.last().is_some_and(|l| l.0 >= no) {
            return;
        }
        self.points.push((no, at));
        if self.points.len() > INDEX_MOST {
            self.step *= 2;
            let step = self.step;
            self.points.retain(|p| p.0 % step == 0);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.points.len()
    }

    pub(crate) fn before(&self, no: u64) -> Option<(u64, usize)> {
        self.points.iter().rev().find(|p| p.0 <= no).copied()
    }
}

/// How a jump finds its frame.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Seek {
    /// Xing's table of contents: frames in all, stream bytes from the Xing frame.
    Toc { frames: u64, bytes: u64 },
    /// VBRI's table.
    Vbri,
    /// Every frame the same length (on average, padding counted): bytes a frame.
    Cbr(f64),
    /// Frames counted from the nearest place in the index.
    Scan,
}

/// Linear resampling of frames at another rate than the stream's (songs joined at two rates).
#[derive(Debug, Clone, Default)]
pub(crate) struct Resample {
    pub(crate) from: u32,
    /// Where the next output falls, in input frames after `last`.
    pos: f64,
    last: Vec<f32>,
}

impl Resample {
    pub(crate) fn run(&mut self, input: &[f32], ch: usize, from: u32, to: u32) -> Vec<f32> {
        let n = input.len() / ch;
        if n == 0 {
            return Vec::new();
        }
        if self.from != from || self.last.len() != ch {
            self.from = from;
            self.pos = 1.0;
            self.last = input[..ch].to_vec();
        }
        let step = from as f64 / to as f64;
        let at = |k: usize, c: usize| if k == 0 { self.last[c] } else { input[(k - 1) * ch + c] };
        let mut out = Vec::with_capacity((n as f64 / step) as usize * ch + ch);
        while self.pos < n as f64 {
            let i = self.pos as usize;
            let f = (self.pos - i as f64) as f32;
            for c in 0..ch {
                out.push(at(i, c) * (1.0 - f) + at(i + 1, c) * f);
            }
            self.pos += step;
        }
        self.pos -= n as f64;
        self.last = input[(n - 1) * ch..].to_vec();
        out
    }
}

/// An MPEG audio stream read a frame at a time.
pub struct Reader {
    /// The stream's rate and channels: its first sound frame's.
    pub rate: u32,
    pub channels: u32,
    /// Layer 1, 2 or 3 (of the first sound frame).
    pub layer: u8,
    pub version: Version,
    /// Frames (a sample a channel) in the stream, gapless trimming done; 0: not known.
    pub total: u64,
    /// The Xing, Info or VBRI header, if the first frame was one (believed or not).
    pub info: Option<Info>,
    /// Whether the header's count was believed.
    pub info_believed: bool,
    /// Frames whose sound was silence because they were damaged.
    pub damaged: u64,
    /// The encoder's delay and padding the stream is trimmed by (LAME's tag).
    pub gapless: Option<(u32, u32)>,
    /// Where the Xing/VBRI frame is (the first frame), and the first sound frame.
    info_at: usize,
    start: usize,
    end: usize,
    at: usize,
    /// The last frame read, for "the same stream".
    last: Option<Header>,
    /// The last free-format length found (the frame without its padding), for the last frame
    /// of a free-format stream, which has none after it.
    free: Option<(Header, usize)>,
    l3: Box<Layer3>,
    l12: Box<Layer12>,
    seek: Seek,
    /// Samples a frame (the first sound frame's).
    spf: u64,
    /// Samples dropped at the start (the encoder's delay and the decoder's 529).
    delay: u64,
    /// Samples still to drop before the next given.
    skip: u64,
    /// Samples still to give before the end (gapless); None: to the data's end.
    left: Option<u64>,
    /// The number of the next frame read (from the first sound frame).
    no: u64,
    index: Index,
    resample: Resample,
    crc_good: u32,
    crc_bad: u32,
}

/// Samples of delay of a decoder made as the standard says (the filterbanks'), which LAME's
/// delay leaves out.
pub const DECODER_DELAY: u64 = 529;

impl Reader {
    /// The stream's first frames read: its rate and channels, the Xing/VBRI header and LAME's
    /// tag, and its length (by the header, by bitrate, or by counting the frames).
    pub fn open(b: &[u8]) -> Result<Reader, Error> {
        let (s, e) = audio_span(b);
        let mut r = Reader {
            rate: 0,
            channels: 0,
            layer: 0,
            version: Version::Mpeg1,
            total: 0,
            info: None,
            info_believed: false,
            damaged: 0,
            gapless: None,
            info_at: s,
            start: s,
            end: e,
            at: s,
            last: None,
            free: None,
            l3: Box::default(),
            l12: Box::default(),
            seek: Seek::Scan,
            spf: 1152,
            delay: 0,
            skip: 0,
            left: None,
            no: 0,
            index: Index { points: Vec::new(), step: 1 },
            resample: Resample::default(),
            crc_good: 0,
            crc_bad: 0,
        };
        let (pos, h, len) = r.find_from(b, s, true).ok_or(Error::Bad("MP3: no MPEG audio frame in it"))?;
        r.info_at = pos;
        r.info = info_frame(&b[..e], pos, &h);
        let (start, first) = if r.info.is_some() {
            match r.find_from(b, pos + len, false) {
                Some((p, h2, _)) => (p, h2),
                None => (pos + len, h),
            }
        } else {
            (pos, h)
        };
        r.start = start;
        r.at = start;
        r.rate = first.rate;
        r.channels = first.channels();
        r.layer = first.layer;
        r.version = first.version;
        r.spf = first.samples() as u64;
        r.index.add(0, start);
        r.last = Some(first);
        let stream = (e - start) as u64;
        // the length, and how to jump
        let believed = r.info.as_ref().and_then(|i| r.believe(i, &first, (e - pos) as u64));
        r.info_believed = believed.is_some();
        let frames = if let Some(frames) = believed {
            let i = r.info.as_ref().expect("believed");
            let (kind, toc, vbri, bytes) = (i.kind, i.toc.is_some(), !i.vbri.is_empty(), i.bytes.map_or((e - pos) as u64, |x| x as u64));
            let cbr = r.constant(b, &first);
            r.seek = match (kind, cbr) {
                // LAME's Info frame: constant bitrate, found exactly by it
                ("Info", Some(bpf)) => Seek::Cbr(bpf),
                ("VBRI", _) if vbri => Seek::Vbri,
                (_, _) if toc && kind != "VBRI" => Seek::Toc { frames, bytes },
                (_, Some(bpf)) => Seek::Cbr(bpf),
                _ => Seek::Scan,
            };
            frames
        } else if let Some(bpf) = r.constant(b, &first) {
            r.seek = Seek::Cbr(bpf);
            (stream as f64 / bpf).round() as u64
        } else {
            r.seek = Seek::Scan;
            r.count(b)
        };
        // gapless: LAME's delay and padding, when the count is believed
        let lame = r.info.as_ref().and_then(|i| i.gapless).filter(|&(d, p)| first.layer == 3 && (d as u64 + p as u64) < frames.max(1) * r.spf);
        r.gapless = lame;
        let all = frames * r.spf;
        match lame {
            Some((d, p)) => {
                r.delay = d as u64 + DECODER_DELAY;
                r.total = all.saturating_sub(d as u64 + p as u64);
                r.left = r.info_believed.then_some(r.total);
                if !r.info_believed {
                    r.total = all.saturating_sub(r.delay);
                }
            }
            None => r.total = all,
        }
        r.skip = r.delay;
        r.at = start;
        r.no = 0;
        r.last = None;
        Ok(r)
    }

    /// The header's frame count, if it can be: each frame on average no shorter or longer than
    /// the stream's can be, its byte count near the file's.
    fn believe(&self, i: &Info, h: &Header, bytes: u64) -> Option<u64> {
        let frames = i.frames? as u64;
        if frames == 0 {
            return None;
        }
        let (low, high) = h.len_range();
        let avg = bytes as f64 / (frames + 1) as f64;
        if avg < low as f64 * 0.95 || avg > high as f64 * 1.05 {
            return None;
        }
        if let Some(said) = i.bytes {
            let said = said as u64;
            let slack = (bytes / 50).max(4096);
            if said > bytes + slack || said + slack < bytes {
                return None;
            }
        }
        Some(frames)
    }

    /// Bytes a frame if every frame has the same bitrate: looked at the start and at a quarter,
    /// half and three quarters of the stream.
    fn constant(&mut self, b: &[u8], first: &Header) -> Option<f64> {
        if first.bitrate == 0 {
            return None;
        }
        let span = self.end - self.start;
        for k in 0..4 {
            let mut at = self.start + span * k / 4;
            if k > 0 {
                let Some((p, _, _)) = self.find_from(b, at, true) else { continue };
                at = p;
            }
            for _ in 0..8 {
                let Some(h) = header(&b[..self.end], at) else { break };
                if h.bitrate != first.bitrate || !h.same_stream(first) {
                    return None;
                }
                at += h.len()?;
            }
        }
        Some(first.samples() as f64 / 8.0 * first.bitrate as f64 * 1000.0 / first.rate as f64)
    }

    /// Counts every frame (once, at the start, for a stream whose length nothing says), filling
    /// the seek index.
    fn count(&mut self, b: &[u8]) -> u64 {
        let (_, no) = self.walk(b, self.start, 0, u64::MAX);
        no
    }

    /// Steps from frame `no` at `at` to frame `want` (or the end): where it is and its number.
    fn walk(&mut self, b: &[u8], mut at: usize, mut no: u64, want: u64) -> (usize, u64) {
        let mut last: Option<Header> = None;
        while no < want {
            let found = self.frame_here(b, at, false, last).map(|(h, l)| (at, h, l)).or_else(|| self.find_from(b, at + 1, true));
            let Some((p, h, len)) = found else { return (self.end, no) };
            self.index.add(no, p);
            last = Some(h);
            at = p + len;
            no += 1;
        }
        (at, no)
    }

    /// The frame at `at`, if one is there: its header and length. `strict`: another frame of its
    /// stream must follow (or the data end); else one of the same stream as `last` is believed
    /// as it is.
    fn frame_here(&mut self, b: &[u8], at: usize, strict: bool, last: Option<Header>) -> Option<(Header, usize)> {
        let d = &b[..self.end];
        let h = header(d, at)?;
        let len = match frame_len(b, self.end, at, &h) {
            Some(l) => l,
            None => {
                // free format with nothing after it: the length found before
                let (_, base) = self.free.filter(|(fh, _)| fh.same_stream(&h))?;
                base + if h.padding { h.slot() } else { 0 }
            }
        };
        if h.bitrate == 0 {
            self.free = Some((h, len - if h.padding { h.slot() } else { 0 }));
        }
        if len < 4 || at + len > self.end {
            return None;
        }
        let next = at + len;
        // followed by another frame of its stream: right after it, or after a few bytes of junk
        let follows = || {
            // (or the stream ends within that: a few bytes of junk at the end)
            next + JUNK_MOST >= self.end
                || d[next..].starts_with(b"ID3")
                || (next..(next + JUNK_MOST).min(self.end)).any(|q| d[q] == 0xFF && header(d, q).is_some_and(|n| n.same_stream(&h)))
        };
        if (!strict && last.is_some_and(|l| l.same_stream(&h))) || follows() {
            Some((h, len))
        } else {
            None
        }
    }

    /// The first frame at or after `from` that another follows (`strict`), or that is
    /// believed as one.
    fn find_from(&mut self, b: &[u8], from: usize, strict: bool) -> Option<(usize, Header, usize)> {
        let mut p = from;
        while p + 4 <= self.end {
            // a tag in the middle (songs joined): stepped over whole
            if let Some(len) = id3v2_len(&b[..self.end], p) {
                p += len.max(1);
                continue;
            }
            if b[p] == 0xFF {
                if let Some((h, len)) = self.frame_here(b, p, strict, None) {
                    return Some((p, h, len));
                }
            }
            p += 1;
        }
        None
    }

    /// The next frame: where it is expected, else the next place one is found.
    fn next_frame(&mut self, b: &[u8]) -> Option<(usize, Header, usize)> {
        if let Some((h, len)) = self.frame_here(b, self.at, false, self.last) {
            return Some((self.at, h, len));
        }
        let found = self.find_from(b, self.at.max(self.start), true);
        if found.is_some() {
            // bytes between: the reservoir cannot reach across them
            self.l3.lose_reservoir();
        }
        found
    }

    /// The next block of sound (a frame's, trimmed where gapless playback says), or None at the
    /// end. A damaged frame is silence, not an error: the time goes on as it should.
    pub fn next(&mut self, b: &[u8]) -> Option<Result<Vec<f32>, Error>> {
        loop {
            if self.left == Some(0) {
                return None;
            }
            let (pos, h, len) = self.next_frame(b)?;
            self.at = pos + len;
            if self.last.is_some_and(|l| !l.same_stream(&h)) {
                // another stream joined on: its own filters and reservoir
                self.l3.reset();
                self.l12.reset();
            }
            self.last = Some(h);
            self.no += 1;
            let pcm = self.decode(&h, &b[pos..pos + len]);
            let out = self.shape(&h, pcm);
            let ch = self.channels as usize;
            let n = out.len() / ch;
            let from = (self.skip.min(n as u64)) as usize;
            self.skip -= from as u64;
            let mut to = n;
            if let Some(left) = &mut self.left {
                let k = ((to - from) as u64).min(*left) as usize;
                to = from + k;
                *left -= k as u64;
            }
            if from < to {
                return Some(Ok(out[from * ch..to * ch].to_vec()));
            }
        }
    }

    /// One frame's sound, in its own channels.
    fn decode(&mut self, h: &Header, frame: &[u8]) -> Vec<f32> {
        let mut out = Vec::with_capacity(h.samples() as usize * h.channels() as usize);
        let outcome = if h.layer == 3 {
            let trusted = !h.crc || self.crc_ok(frame, h.side_len() * 8);
            self.l3.decode(h, frame, trusted, &mut out)
        } else {
            let check = self.crc_good > 0 || self.crc_bad < 8;
            let (o, crc) = self.l12.decode(h, frame, check, &mut out);
            match crc {
                Some(true) => self.crc_good += 1,
                Some(false) => self.crc_bad += 1,
                None => {}
            }
            o
        };
        if outcome == Outcome::Damaged {
            self.damaged += 1;
        }
        out
    }

    /// Whether a Layer III frame's CRC matches; after eight frames none of which matched, the
    /// encoder is taken to write them wrong and they are no longer looked at.
    fn crc_ok(&mut self, frame: &[u8], bits: usize) -> bool {
        if self.crc_good == 0 && self.crc_bad >= 8 {
            return true;
        }
        let ok = crc_matches(frame, bits);
        if ok {
            self.crc_good += 1;
        } else {
            self.crc_bad += 1;
        }
        ok
    }

    /// A frame's sound in the stream's channels and at its rate.
    fn shape(&mut self, h: &Header, pcm: Vec<f32>) -> Vec<f32> {
        let (have, want) = (h.channels() as usize, self.channels as usize);
        let pcm = match (have, want) {
            (a, b) if a == b => pcm,
            (1, 2) => pcm.iter().flat_map(|&v| [v, v]).collect(),
            (2, 1) => pcm.chunks_exact(2).map(|p| (p[0] + p[1]) * 0.5).collect(),
            _ => pcm,
        };
        if h.rate == self.rate {
            self.resample.from = 0;
            pcm
        } else {
            self.resample.run(&pcm, want, h.rate, self.rate)
        }
    }

    /// Where frame `f` (counted from the first sound frame) is, by the stream's way of jumping:
    /// its place and the number of the frame found there (exact by counting and for constant
    /// bitrate, an estimate by a table).
    fn locate(&mut self, b: &[u8], f: u64) -> Option<(usize, u64)> {
        // near the start, or where frames were already counted: counted again, exactly (a
        // table's estimate is only for where nothing is known yet)
        let known = f < 16 || self.index.points.last().is_some_and(|&(no, _)| no >= f);
        let how = if known && !matches!(self.seek, Seek::Cbr(_)) { Seek::Scan } else { self.seek };
        match how {
            Seek::Scan => {
                let (from_no, from_at) = self.index.before(f).unwrap_or((0, self.start));
                let (at, no) = self.walk(b, from_at, from_no, f);
                (no == f && at < self.end).then_some((at, no))
            }
            Seek::Cbr(bpf) => {
                let guess = self.start + (f as f64 * bpf) as usize;
                let (p, _, _) = self.find_from(b, guess.saturating_sub(2).max(self.start), true)?;
                Some((p, ((p - self.start) as f64 / bpf).round() as u64))
            }
            Seek::Toc { frames, bytes } => {
                let toc = self.info.as_ref()?.toc?;
                let pct = (f as f64 * 100.0 / frames.max(1) as f64).clamp(0.0, 100.0);
                let i = (pct as usize).min(99);
                let a = toc[i] as f64;
                let z = if i < 99 { toc[i + 1] as f64 } else { 256.0 };
                let off = (a + (z - a) * (pct - i as f64)) / 256.0 * bytes as f64;
                let guess = (self.info_at + off as usize).max(self.start);
                let (p, _, _) = self.find_from(b, guess, true)?;
                Some((p, f))
            }
            Seek::Vbri => {
                let info = self.info.as_ref()?;
                let per = info.vbri_per.max(1) as u64;
                let k = (f / per) as usize;
                let before: u64 = info.vbri.iter().take(k).map(|&x| x as u64).sum();
                let this = info.vbri.get(k).copied().unwrap_or(0) as u64;
                let off = before + this * (f % per) / per;
                let guess = (self.info_at + off as usize).max(self.start);
                let (p, _, _) = self.find_from(b, guess, true)?;
                Some((p, f))
            }
        }
    }

    /// Moves to sample `sample` (a channel, after gapless trimming): the frame holding it is
    /// found, the frames before it decoded and thrown away (the bit reservoir and the filters
    /// primed), and the samples of it before the one asked for dropped. Where the next block
    /// starts: the sample asked for, but where the frame's number is an estimate (a table of
    /// contents) the estimate's; past the end, the end.
    pub fn seek(&mut self, b: &[u8], sample: u64) -> u64 {
        let target = if self.total > 0 { sample.min(self.total) } else { sample };
        let s = target + self.delay;
        let f = s / self.spf;
        self.l3.reset();
        self.l12.reset();
        self.resample = Resample::default();
        self.last = None;
        let Some((pos, landed)) = self.locate(b, f) else {
            self.at = self.end;
            self.left = Some(0);
            return self.total;
        };
        // prime: back far enough for the reservoir (511 bytes) and two frames for the filters
        let back = 511 + 2 * self.last_len_guess(b, pos) + 64;
        let mut at = pos.saturating_sub(back).max(self.start);
        if at < pos {
            if let Some((p, _, _)) = self.find_from(b, at, true) {
                at = p;
            } else {
                at = pos;
            }
        }
        self.at = at;
        let mut guard = 0;
        while self.at < pos && guard < 64 {
            let Some((p, h, len)) = self.next_frame(b) else { break };
            if p >= pos {
                self.at = p;
                break;
            }
            self.at = p + len;
            self.last = Some(h);
            let _ = self.decode(&h, &b[p..p + len]);
            guard += 1;
        }
        if self.at > pos || guard >= 64 {
            // the priming did not meet the frame: start there, cold
            self.l3.reset();
            self.l12.reset();
            self.at = pos;
        }
        self.no = landed;
        let first = landed * self.spf;
        self.skip = s.saturating_sub(first);
        let at_sample = (first + self.skip).saturating_sub(self.delay);
        self.left = match (self.gapless, self.info_believed) {
            (Some(_), true) => Some(self.total.saturating_sub(at_sample)),
            _ => None,
        };
        at_sample
    }

    /// How many places the seek index holds.
    pub fn index_len(&self) -> usize {
        self.index.len()
    }

    /// A frame's length near `at` (for how far back to prime).
    fn last_len_guess(&self, b: &[u8], at: usize) -> usize {
        header(&b[..self.end], at).and_then(|h| h.len()).unwrap_or(1441)
    }
}

/// How many places an index keeps after `n` frames (for tests of its size).
#[cfg(test)]
pub(crate) fn index_after(n: u64) -> usize {
    let mut i = Index { points: Vec::new(), step: 1 };
    for k in 0..n {
        i.add(k, k as usize);
    }
    i.len()
}

/// Decodes a whole MPEG audio stream (for tests and short sounds): floats, channels interleaved.
pub fn decode(b: &[u8]) -> Result<(u32, u32, Vec<f32>), Error> {
    let mut r = Reader::open(b)?;
    let mut out = Vec::new();
    while let Some(block) = r.next(b) {
        out.extend(block?);
    }
    Ok((r.rate, r.channels, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAV file's samples as floats (16-bit PCM).
    fn wav_floats(b: &[u8]) -> (u32, u32, Vec<f32>) {
        let i = crate::wav::info(b).expect("a WAV");
        let s = (0..((i.data.1 - i.data.0) / 2)).map(|k| crate::wav::sample(b, &i, k)).collect();
        (i.rate, i.channels, s)
    }

    /// An MP3 decoded here against the same decoded by another decoder (PHAI_MP3, PHAI_MP3_REF a
    /// 16-bit WAV); skipped when they are not given. The best alignment within two frames is
    /// found first (decoders differ in what they trim).
    #[test]
    fn against_a_reference_when_given() {
        let (Ok(mp3), Ok(reference)) = (std::env::var("PHAI_MP3"), std::env::var("PHAI_MP3_REF")) else {
            eprintln!("PHAI_MP3 and PHAI_MP3_REF not set: skipped");
            return;
        };
        let b = std::fs::read(&mp3).unwrap();
        let mut r = Reader::open(&b).unwrap();
        let mut got = Vec::new();
        while let Some(block) = r.next(&b) {
            got.extend(block.unwrap());
        }
        let (rate, ch) = (r.rate, r.channels);
        if let Ok(dump) = std::env::var("PHAI_MP3_DUMP") {
            std::fs::write(dump, got.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        }
        let (rr, rc, want) = wav_floats(&std::fs::read(&reference).unwrap());
        assert_eq!((rate, ch), (rr, rc));
        let ch = ch as usize;
        eprintln!("{mp3}: {} frames of ours, {} of the reference; info {:?} believed {}, gapless {:?}, damaged {}", got.len() / ch, want.len() / ch, r.info.as_ref().map(|i| (i.kind, i.frames)), r.info_believed, r.gapless, r.damaged);
        let mut best = (f64::MAX, 0i64);
        for shift in -2304i64..=2304 {
            let mut err = 0f64;
            let mut n = 0;
            for k in (0..want.len() / ch).step_by(7) {
                let j = k as i64 + shift;
                if j < 0 || j as usize >= got.len() / ch {
                    continue;
                }
                err += (got[j as usize * ch] - want[k * ch]).abs() as f64;
                n += 1;
            }
            if n > 1000 && err / (n as f64) < best.0 {
                best = (err / n as f64, shift);
            }
        }
        let shift = best.1;
        let (mut worst, mut sq, mut sig, mut n) = (0f32, 0f64, 0f64, 0);
        for k in 0..want.len() / ch {
            let j = k as i64 + shift;
            if j < 0 || j as usize >= got.len() / ch {
                continue;
            }
            for c in 0..ch {
                // the reference is 16 bits: clipped where the encoder overshot
                let d = got[j as usize * ch + c].clamp(-1.0, 32767.0 / 32768.0) - want[k * ch + c];
                worst = worst.max(d.abs());
                sq += (d * d) as f64;
                sig += (want[k * ch + c] * want[k * ch + c]) as f64;
                n += 1;
            }
        }
        let snr = 10.0 * (sig / sq.max(1e-30)).log10();
        eprintln!("aligned at {shift}: largest difference {worst:.2e} ({:.1} of 16 bits), {n} samples, signal to difference {snr:.1} dB", worst * 32768.0);
        eprintln!("{}", crate::mp3::census(&b));
        assert!(snr > 60.0, "{snr}");
    }
}
