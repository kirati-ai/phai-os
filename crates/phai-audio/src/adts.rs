//! `.aac` files: ADTS frames (13818-7 6.2, 14496-3 1.A.2) one after another, read in
//! [`crate::stream`]'s shape with [`crate::aac`]'s decoder. ID3v2 tags at the start (and APE,
//! ID3v1 at the end, as MP3 files carry them) and junk between frames are stepped over.
//!
//! What it does when things are not as they should be:
//! - A frame is believed when another frame of its stream follows it (or the data ends with it);
//!   elsewhere the next place where one frame follows another is looked for, byte by byte.
//! - A frame whose length lies (another frame does not begin where it says it ends) is taken to
//!   end where the next frame is found, so its time is kept.
//! - A frame that cannot be decoded is silence and the time goes on; [`Reader::damaged`] counts
//!   them. A CRC is checked once one has matched (the parts it covers are as read here).
//! - The length is found by stepping through every frame's header once, at the start; the jump
//!   index keeps at most [`crate::mpeg::INDEX_MOST`] places, however long the stream.
//! - The rate or channels changing in the middle (streams joined): the stream's own (its first
//!   frame's) are kept; other channels are mixed to them, another rate resampled.
//! - HE-AAC (SBR, PS): its AAC-LC core is decoded at the core's rate (half the full rate),
//!   without the higher band SBR would add; [`Reader::he_aac`] says it was seen.

use crate::aac::{self, Decoder, Header};
use crate::mpeg::{self, Index, Resample, JUNK_MOST};
use crate::Error;

/// Whether the frame at `at` (whose header is `h`) is followed by another of its stream: right
/// after it or after a few bytes of junk, or the data (or a tag) begins there. The bytes to take
/// as the frame: its length, or up to the next frame when bytes lie between (a length that lies
/// short by a few bytes is then whole again; junk is never read by the block).
fn followed(d: &[u8], at: usize, h: &Header) -> Option<usize> {
    let next = at + h.len;
    if next > d.len() {
        return None;
    }
    if next + JUNK_MOST >= d.len() || d[next..].starts_with(b"ID3") || aac::header(d, next).is_some_and(|n| n.same_stream(h)) {
        return Some(h.len);
    }
    (next..(next + JUNK_MOST).min(d.len())).find(|&q| d[q] == 0xFF && aac::header(d, q).is_some_and(|n| n.same_stream(h))).map(|q| q - at)
}

/// `n` frames of one stream in a row from `at` (the data may end after the last whole one).
fn chain(b: &[u8], mut at: usize, n: usize) -> bool {
    let mut first: Option<Header> = None;
    for k in 0..n {
        if k > 0 && at == b.len() {
            return true;
        }
        let Some(h) = aac::header(b, at) else { return false };
        if first.is_some_and(|f| !f.same_stream(&h)) || at + h.len > b.len() {
            return false;
        }
        first = Some(h);
        at += h.len;
    }
    true
}

/// Whether `b` is an ADTS stream: two frames in a row at its start (after any ID3v2 tag), or
/// three in a row within its first 64 KiB.
pub fn is_adts(b: &[u8]) -> bool {
    is_adts_at_start(b) || (1..b.len().min(64 << 10)).any(|p| b[p] == 0xFF && chain(b, p, 3))
}

/// Two frames in a row where the sound begins (after the ID3v2 tags).
pub fn is_adts_at_start(b: &[u8]) -> bool {
    chain(b, mpeg::id3v2_end(b), 2)
}

/// What the head of a stream says, for a program that reads only the start of a file (a music
/// library): the first frame, where it is, and the length estimated from the frames there.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub header: Header,
    pub at: usize,
    /// Channels by the configuration (0: a program config element says; not read here).
    pub channels: u32,
    /// Seconds: the stream's bytes over the average frame of those in the head.
    pub seconds: f64,
}

/// The first frame in `b` (the bytes after any ID3v2 tag) that another follows, and the length
/// `stream_bytes` (the file's without its tags) holds at the average frame length seen.
pub fn head(b: &[u8], stream_bytes: u64) -> Option<Head> {
    let at = (0..b.len().saturating_sub(6)).find(|&p| b[p] == 0xFF && aac::header(b, p).is_some_and(|h| p + h.len >= b.len() || chain(b, p, 2)))?;
    let header = aac::header(b, at)?;
    let (mut p, mut frames, mut samples) = (at, 0u64, 0u64);
    while let Some(h) = aac::header(b, p) {
        if !h.same_stream(&header) || p + h.len > b.len() {
            break;
        }
        frames += 1;
        samples += h.samples();
        p += h.len;
    }
    let seconds = if frames > 0 {
        let per_byte = samples as f64 / (p - at) as f64;
        stream_bytes.saturating_sub(at as u64) as f64 * per_byte / header.rate as f64
    } else {
        0.0
    };
    let channels = [0, 1, 2, 3, 6, 6, 6, 8][header.channel_config as usize];
    Some(Head { header, at, channels, seconds })
}

/// An ADTS stream read a frame at a time.
pub struct Reader {
    /// The stream's rate and channels: its first frame's.
    pub rate: u32,
    pub channels: u32,
    /// Frames (a sample a channel) in the stream.
    pub total: u64,
    /// Frames whose sound was silence because they were damaged.
    pub damaged: u64,
    /// SBR (HE-AAC) was seen: the core alone is decoded.
    pub he_aac: bool,
    /// The first frame's header.
    pub first: Header,
    start: usize,
    end: usize,
    at: usize,
    last: Option<Header>,
    dec: Box<Decoder>,
    /// Blocks (1024 samples) from the start, of the next frame read.
    no: u64,
    index: Index,
    /// Samples still to drop before the next given (after a jump).
    skip: u64,
    resample: Resample,
    crc_good: u32,
}

impl Reader {
    /// The stream's first frames read: its rate and channels, and its length by stepping through
    /// every frame.
    pub fn open(b: &[u8]) -> Result<Reader, Error> {
        let (s, e) = mpeg::audio_span(b);
        let d = &b[..e];
        let pos = (s..e.saturating_sub(6)).find(|&p| d[p] == 0xFF && aac::header(d, p).is_some_and(|h| followed(d, p, &h).is_some())).ok_or(Error::Bad("AAC: no ADTS frame in it"))?;
        let first = aac::header(d, pos).ok_or(Error::Bad("AAC: no ADTS frame in it"))?;
        if first.profile == 2 && first.mpeg2 {
            return Err(Error::Bad("AAC: SSR, not AAC-LC"));
        }
        let mut r = Reader {
            rate: first.rate,
            channels: 0,
            total: 0,
            damaged: 0,
            he_aac: false,
            first,
            start: pos,
            end: e,
            at: pos,
            last: None,
            dec: Box::new(Decoder::from_adts(&first)),
            no: 0,
            index: Index::new(),
            skip: 0,
            resample: Resample::default(),
            crc_good: 0,
        };
        // the channels: by the configuration, else by the first frames (a program config
        // element); the first frame decoded in any case, for SBR (HE-AAC) seen in it
        let mut tried = 0;
        while (r.dec.channels() == 0 || tried == 0) && tried < 16 {
            let Some((p, h, len)) = r.next_from(b, r.at, r.last) else { break };
            let mut out = Vec::new();
            let _ = r.dec.decode_adts(&b[p..p + len], &h, &mut out);
            r.at = p + len;
            r.last = Some(h);
            tried += 1;
        }
        if r.dec.channels() == 0 {
            r.dec.force_stereo();
        }
        r.channels = r.dec.channels();
        r.he_aac = r.dec.sbr;
        r.dec.reset();
        r.dec.census = aac::Census::default();
        // the length: every frame stepped through once
        let (_, blocks) = r.walk(b, pos, 0, u64::MAX);
        r.total = blocks * 1024;
        r.at = pos;
        r.last = None;
        r.no = 0;
        Ok(r)
    }

    /// The frame at or after `at`: where expected (believed when followed, or when its stream is
    /// `last`'s: then it ends where the next frame is found), else the next place one frame
    /// follows another. Its place, header and length.
    fn next_from(&self, b: &[u8], at: usize, last: Option<Header>) -> Option<(usize, Header, usize)> {
        let d = &b[..self.end];
        if let Some(h) = aac::header(d, at) {
            if let Some(len) = followed(d, at, &h) {
                return Some((at, h, len));
            }
            if last.is_some_and(|l| l.same_stream(&h)) {
                let next = self.find_from(b, at + 1).map_or(self.end, |f| f.0);
                return Some((at, h, next - at));
            }
        }
        self.find_from(b, at.max(self.start))
    }

    /// The first frame at or after `from` that another follows.
    fn find_from(&self, b: &[u8], from: usize) -> Option<(usize, Header, usize)> {
        let d = &b[..self.end];
        let mut p = from;
        while p + 7 <= self.end {
            if d[p] == b'I' && d[p..].starts_with(b"ID3") {
                // a tag in the middle (streams joined): stepped over whole
                let after = mpeg::id3v2_end(&d[p..]);
                if after > 0 {
                    p += after;
                    continue;
                }
            }
            if d[p] == 0xFF {
                if let Some(h) = aac::header(d, p) {
                    if let Some(len) = followed(d, p, &h) {
                        return Some((p, h, len));
                    }
                }
            }
            p += 1;
        }
        None
    }

    /// Steps from block `no` at `at` to the frame holding block `want` (or the end): where it is
    /// and its first block's number; the index filled on the way.
    fn walk(&mut self, b: &[u8], mut at: usize, mut no: u64, want: u64) -> (usize, u64) {
        let mut last = None;
        loop {
            let Some((p, h, len)) = self.next_from(b, at, last) else { return (self.end, no) };
            self.index.add(no, p);
            if no + h.blocks as u64 > want {
                return (p, no);
            }
            last = Some(h);
            at = p + len;
            no += h.blocks as u64;
        }
    }

    /// The next block of sound (a frame's), or None at the end. A damaged frame is silence.
    pub fn next(&mut self, b: &[u8]) -> Option<Result<Vec<f32>, Error>> {
        loop {
            let (pos, h, len) = self.next_from(b, self.at, self.last)?;
            if self.last.is_some_and(|l| !l.same_stream(&h)) {
                self.dec.reset();
            }
            self.at = pos + len;
            self.last = Some(h);
            self.no += h.blocks as u64;
            let pcm = self.decode(&h, &b[pos..pos + len]);
            let out = if h.rate == self.rate {
                self.resample.from = 0;
                pcm
            } else {
                self.resample.run(&pcm, self.channels as usize, h.rate, self.rate)
            };
            let ch = self.channels as usize;
            let n = out.len() / ch;
            let from = self.skip.min(n as u64) as usize;
            self.skip -= from as u64;
            if from < n {
                return Some(Ok(if from == 0 { out } else { out[from * ch..].to_vec() }));
            }
        }
    }

    /// One frame's sound in the stream's channels (silence when it cannot be decoded).
    fn decode(&mut self, h: &Header, frame: &[u8]) -> Vec<f32> {
        let mut out = Vec::with_capacity(h.blocks * 1024 * self.channels as usize);
        let r = self.dec.decode_adts(frame, h, &mut out);
        self.he_aac |= self.dec.sbr;
        let silent = match r {
            Ok(Some(false)) if self.crc_good > 0 => true,
            Ok(Some(true)) => {
                self.crc_good += 1;
                false
            }
            Ok(_) => false,
            Err(_) => true,
        };
        let want = h.blocks * 1024 * self.channels as usize;
        if silent || out.len() != want {
            if silent {
                self.damaged += 1;
                self.dec.reset();
            }
            out.clear();
            out.resize(want, 0.0);
        }
        out
    }

    /// Moves to sample `sample` (a channel): the frame holding it is found (counted from the
    /// nearest place in the index), the frame before it decoded and thrown away (so the overlap is
    /// as it was), and the samples before the one asked for dropped. Where the next block starts:
    /// the sample asked for; past the end, the end.
    pub fn seek(&mut self, b: &[u8], sample: u64) -> u64 {
        let target = sample.min(self.total);
        let want = target / 1024;
        self.dec.reset();
        self.resample = Resample::default();
        let (from_no, from_at) = self.index.before(want).unwrap_or((0, self.start));
        let (pos, no) = self.walk(b, from_at, from_no, want);
        if pos >= self.end || no > want {
            self.at = self.end;
            self.last = None;
            self.skip = 0;
            return self.total;
        }
        // the frame before, decoded for its overlap
        if no > 0 {
            let (p0, n0) = match self.index.before(no - 1) {
                Some((i_no, i_at)) => self.walk(b, i_at, i_no, no - 1),
                None => self.walk(b, self.start, 0, no - 1),
            };
            if p0 < pos && n0 < no {
                if let Some((p, h, len)) = self.next_from(b, p0, aac::header(b, p0)) {
                    if p + len <= pos {
                        let _ = self.decode(&h, &b[p..p + len]);
                    }
                }
            }
        }
        self.at = pos;
        self.last = aac::header(&b[..self.end], pos);
        self.no = no;
        self.skip = target - no * 1024;
        target
    }

    /// What the frames decoded so far used.
    pub fn census(&self) -> &crate::aac::Census {
        &self.dec.census
    }

    /// How many places the jump index holds.
    pub fn index_len(&self) -> usize {
        self.index.len()
    }
}

/// Decodes a whole ADTS stream (for tests and short sounds): rate, channels, samples interleaved.
pub fn decode(b: &[u8]) -> Result<(u32, u32, Vec<f32>), Error> {
    let mut r = Reader::open(b)?;
    let mut out = Vec::new();
    while let Some(block) = r.next(b) {
        out.extend(block?);
    }
    Ok((r.rate, r.channels, out))
}
