//! Ogg Opus files (RFC 7845) on the Ogg pages `vorbis` reads (RFC 3533): OpusHead (pre-skip,
//! output gain, channel mapping families 0, 1 and 255 up to 8 channels, coupled streams),
//! OpusTags kept for the tags, granule positions at 48 kHz, the beginning and end trimmed as the
//! granules say, and seeking by halving with the 80 ms pre-roll of RFC 7845 6. A packet is read
//! a block at a time; the bytes stay the caller's.

use std::collections::VecDeque;

use crate::opus::{packet_samples, MultiStream};
use crate::vorbis::{last_granule, page, page_from};
use crate::Error;

/// The pre-roll before a jump (RFC 7845 6: at least 80 ms).
pub const PREROLL: u64 = 3840;

pub fn is_ogg_opus(b: &[u8]) -> bool {
    b.starts_with(b"OggS") && b.windows(8).take(64).any(|w| w == b"OpusHead")
}

/// What OpusHead says (RFC 7845 5.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub channels: usize,
    pub pre_skip: u64,
    pub input_rate: u32,
    /// The output gain, Q7.8 dB.
    pub gain_q8: i16,
    pub family: u8,
    pub streams: usize,
    pub coupled: usize,
    pub mapping: Vec<u8>,
}

pub fn read_head(p: &[u8]) -> Result<Head, Error> {
    if p.len() < 19 || &p[..8] != b"OpusHead" {
        return Err(Error::Bad("Ogg Opus: no OpusHead"));
    }
    if p[8] >> 4 != 0 {
        return Err(Error::Bad("Ogg Opus: a version not read here"));
    }
    let channels = p[9] as usize;
    let pre_skip = u16::from_le_bytes([p[10], p[11]]) as u64;
    let input_rate = u32::from_le_bytes([p[12], p[13], p[14], p[15]]);
    let gain_q8 = i16::from_le_bytes([p[16], p[17]]);
    let family = p[18];
    if channels == 0 {
        return Err(Error::Bad("Ogg Opus: no channels"));
    }
    let (streams, coupled, mapping) = if family == 0 {
        if channels > 2 {
            return Err(Error::Bad("Ogg Opus: family 0 with more than two channels"));
        }
        (1, channels - 1, (0..channels as u8).collect())
    } else {
        let streams = *p.get(19).ok_or(Error::Short)? as usize;
        let coupled = *p.get(20).ok_or(Error::Short)? as usize;
        let mapping = p.get(21..21 + channels).ok_or(Error::Short)?.to_vec();
        if family == 1 && channels > 8 {
            return Err(Error::Bad("Ogg Opus: family 1 with more than eight channels"));
        }
        if family != 1 && family != 255 {
            return Err(Error::Bad("Ogg Opus: a channel mapping family not read here (ambisonics)"));
        }
        (streams, coupled, mapping)
    };
    if channels > 8 {
        return Err(Error::Bad("Ogg Opus: more than eight channels"));
    }
    if streams == 0 || coupled > streams || mapping.iter().any(|&m| m != 255 && m as usize >= streams + coupled) {
        return Err(Error::Bad("Ogg Opus: a channel mapping that does not add up"));
    }
    Ok(Head { channels, pre_skip, input_rate, gain_q8, family, streams, coupled, mapping })
}

fn serial(b: &[u8], at: usize) -> u32 {
    b.get(at + 14..at + 18).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// An Ogg Opus stream read a packet at a time.
pub struct Reader {
    pub channels: u32,
    pub head: Head,
    /// Samples a channel that play (after the pre-skip, to the end's granule); 0: not known.
    pub total: u64,
    /// The OpusTags packet (its "OpusTags" first): the tags, as Vorbis comments.
    pub tags: Vec<u8>,
    gain: f32,
    serial: u32,
    ms: MultiStream,
    /// The granule of the first sample that plays, and of the first past the end.
    origin: u64,
    end: Option<u64>,
    /// The granule where the audio begins (less than 0 when the first page trims its start).
    base: i64,
    at: usize,
    audio_at: usize,
    pending: VecDeque<(Vec<u8>, Option<u64>)>,
    cur: Vec<u8>,
    drop_continued: bool,
    /// The granule of the next packet's first sample; resynchronized by a page's granule after
    /// a damaged page.
    granule: i64,
    resync: bool,
    /// After a jump: the granule from which samples are given.
    skip_to: u64,
    /// Samples a channel given out so far, from the first that plays.
    pub position: u64,
}

#[cfg(test)]
impl Reader {
    /// Bytes and packets held between pages (for the tests: they must not grow).
    pub fn held(&self) -> (usize, usize) {
        (self.cur.len(), self.pending.len())
    }
}

impl Reader {
    pub fn open(b: &[u8]) -> Result<Reader, Error> {
        let first = page(b, 0)?;
        let serial0 = serial(b, 0);
        let mut at = 0usize;
        let mut heads: Vec<Vec<u8>> = Vec::new();
        let mut cur = Vec::new();
        let mut pending = VecDeque::new();
        let _ = first;
        let mut pages = 0;
        while heads.len() < 2 {
            let p = page(b, at)?;
            pages += 1;
            if pages > 1000 {
                return Err(Error::Bad("Ogg Opus: no OpusTags"));
            }
            if serial(b, at) == serial0 {
                let mut q = p.body;
                for &s in p.table {
                    cur.extend_from_slice(&b[q..q + s as usize]);
                    q += s as usize;
                    if s < 255 {
                        let whole = std::mem::take(&mut cur);
                        if heads.len() < 2 {
                            heads.push(whole);
                        } else {
                            pending.push_back((whole, None));
                        }
                    }
                }
            }
            at = p.end;
        }
        let head = read_head(&heads[0])?;
        if !heads[1].starts_with(b"OpusTags") {
            return Err(Error::Bad("Ogg Opus: no OpusTags"));
        }
        let ms = MultiStream::new(head.channels, head.streams, head.coupled, &head.mapping)?;
        let gain = 10f32.powf(head.gain_q8 as f32 / (20.0 * 256.0));
        let mut r = Reader {
            channels: head.channels as u32,
            total: 0,
            tags: heads[1].clone(),
            gain,
            serial: serial0,
            ms,
            origin: head.pre_skip,
            end: None,
            base: 0,
            at,
            audio_at: at,
            pending,
            cur,
            drop_continued: false,
            granule: 0,
            resync: false,
            skip_to: 0,
            position: 0,
            head,
        };
        r.base = r.find_base(b);
        r.granule = r.base;
        // the first sample that plays: the pre-skip counted from where the audio begins, or from
        // granule 0 when the first page says it began before (RFC 7845 4.5: such a start is
        // trimmed, as a muxer that cuts a stream's start writes it)
        r.origin = r.head.pre_skip + r.base.max(0) as u64;
        let last = last_granule(b);
        if last > r.origin {
            r.end = Some(last);
            r.total = last - r.origin;
        }
        Ok(r)
    }

    /// The granule where the first audio packet begins: the first audio page's granule less the
    /// samples of the packets that end on it and before it (RFC 7845 4.5).
    fn find_base(&self, b: &[u8]) -> i64 {
        let mut at = self.audio_at;
        let mut sum = 0i64;
        let mut cur: Vec<u8> = self.cur.clone();
        for (p, _) in &self.pending {
            sum += packet_samples(p).unwrap_or(0) as i64;
        }
        for _ in 0..64 {
            let Ok(p) = page(b, at) else { return 0 };
            if serial(b, at) == self.serial {
                let mut q = p.body;
                for &s in p.table {
                    cur.extend_from_slice(&b[q..q + s as usize]);
                    q += s as usize;
                    if s < 255 {
                        let whole = std::mem::take(&mut cur);
                        sum += packet_samples(&whole).unwrap_or(0) as i64;
                    }
                }
                if p.granule != u64::MAX {
                    return p.granule as i64 - sum;
                }
            }
            at = p.end;
        }
        0
    }

    /// The samples the next packet gives (its first stream's TOC).
    fn duration(p: &[u8]) -> usize {
        packet_samples(p).unwrap_or(0)
    }

    /// The next block (48 kHz, channels interleaved in the stream's order, floats about -1..1),
    /// None at the end. A damaged page or packet is an error; the next call goes on.
    pub fn next(&mut self, b: &[u8]) -> Option<Result<Vec<f32>, Error>> {
        loop {
            if let Some((p, g)) = self.pending.pop_front() {
                let dur = Self::duration(&p) as i64;
                if self.resync {
                    if let Some(g) = g {
                        self.granule = g as i64 - dur;
                        self.resync = false;
                    }
                }
                let g0 = self.granule;
                let pcm = match self.ms.decode(&p) {
                    Ok(v) => v,
                    Err(e) => {
                        self.granule += dur;
                        return Some(Err(e));
                    }
                };
                let ch = self.channels as usize;
                let frames = (pcm.len() / ch) as i64;
                self.granule += frames;
                let floor = self.origin.max(self.skip_to) as i64;
                let lo = (floor - g0).clamp(0, frames);
                let hi = match self.end {
                    Some(e) => (e as i64 - g0).clamp(0, frames),
                    None => frames,
                };
                if lo >= hi {
                    if self.end.is_some_and(|e| g0 >= e as i64) {
                        // past the end's granule: nothing more plays
                        self.pending.clear();
                        self.at = b.len();
                        return None;
                    }
                    continue;
                }
                let scale = self.gain / 32768.0;
                let out: Vec<f32> = pcm[lo as usize * ch..hi as usize * ch].iter().map(|v| v * scale).collect();
                self.position = (g0 + hi) as u64 - self.origin;
                return Some(Ok(out));
            }
            match self.read_page(b) {
                None => return None,
                Some(Err(e)) => return Some(Err(e)),
                Some(Ok(())) => {}
            }
        }
    }

    fn read_page(&mut self, b: &[u8]) -> Option<Result<(), Error>> {
        if self.at + 27 > b.len() {
            return None;
        }
        let pg = match page(b, self.at) {
            Ok(p) => p,
            Err(e) => {
                self.cur.clear();
                self.drop_continued = true;
                self.resync = true;
                self.at = page_from(b, self.at + 1).unwrap_or(b.len());
                return Some(Err(e));
            }
        };
        if serial(b, self.at) != self.serial {
            self.at = pg.end;
            return Some(Ok(()));
        }
        let mut q = pg.body;
        let mut first = true;
        let continued = pg.flags & 1 == 1;
        let mut done: Vec<Vec<u8>> = Vec::new();
        for &s in pg.table {
            self.cur.extend_from_slice(&b[q..q + s as usize]);
            q += s as usize;
            if s < 255 {
                let whole = std::mem::take(&mut self.cur);
                if !(first && continued && self.drop_continued) {
                    done.push(whole);
                }
                first = false;
            }
        }
        if !continued || !first {
            self.drop_continued = false;
        }
        let n = done.len();
        for (k, p) in done.into_iter().enumerate() {
            let g = (k + 1 == n && pg.granule != u64::MAX).then_some(pg.granule);
            self.pending.push_back((p, g));
        }
        // a packet longer than any Opus packet can be is junk: dropped
        if self.cur.len() > 1 << 20 {
            self.cur.clear();
            self.drop_continued = true;
        }
        self.at = pg.end;
        Some(Ok(()))
    }

    /// Moves to sample `sample` (from the first that plays): the page 80 ms before it found by
    /// halving, decoded from there and dropped up to the sample, so what follows is what a reading
    /// from the start gives (within the decoder's memory before the pre-roll). Where it lands.
    pub fn seek(&mut self, b: &[u8], sample: u64) -> u64 {
        let target = match self.end {
            Some(e) => (self.origin + sample).min(e),
            None => self.origin + sample,
        };
        let want = target.saturating_sub(PREROLL);
        self.pending.clear();
        self.cur.clear();
        self.ms.reset();
        self.resync = false;
        let (mut lo, mut hi) = (self.audio_at, b.len());
        let mut best: Option<(usize, u64)> = None;
        for _ in 0..64 {
            if lo >= hi {
                break;
            }
            let mid = lo + (hi - lo) / 2;
            let Some(p) = page_from(b, mid).filter(|p| *p < hi) else {
                hi = mid;
                continue;
            };
            let Ok(pg) = page(b, p) else { break };
            if serial(b, p) != self.serial || pg.granule == u64::MAX {
                // a page that says nothing of time: look on from its end
                if pg.end >= hi {
                    hi = mid;
                } else {
                    lo = pg.end.max(lo + 1);
                }
                continue;
            }
            if pg.granule <= want {
                best = Some((p, pg.granule));
                lo = pg.end;
            } else {
                hi = mid;
            }
        }
        match best {
            Some((p, g)) if g as i64 > self.base => {
                let Ok(pg) = page(b, p) else { return self.restart(target) };
                // the packet begun on that page and not ended there is read whole
                let mut q = pg.body;
                let mut tail_from = None;
                for (k, &s) in pg.table.iter().enumerate() {
                    q += s as usize;
                    if s < 255 {
                        tail_from = Some((k + 1, q));
                    }
                }
                // a page that ends no packet has nothing whole from its start: what continues
                // from it is dropped
                self.drop_continued = tail_from.is_none();
                self.cur = match tail_from {
                    Some((_, at)) => b[at..pg.end].to_vec(),
                    None => Vec::new(),
                };
                self.at = pg.end;
                self.granule = g as i64;
            }
            _ => return self.restart(target),
        }
        self.skip_to = target;
        self.position = target - self.origin;
        self.position
    }

    fn restart(&mut self, target: u64) -> u64 {
        self.at = self.audio_at;
        self.cur.clear();
        self.drop_continued = false;
        self.granule = self.base;
        self.skip_to = target;
        self.position = target - self.origin;
        self.position
    }
}

/// A whole Ogg Opus file decoded: (channels, samples interleaved, 48 kHz).
pub fn decode(b: &[u8]) -> Result<(u32, Vec<f32>), Error> {
    let mut r = Reader::open(b)?;
    let mut v = Vec::new();
    while let Some(block) = r.next(b) {
        if let Ok(block) = block {
            v.extend(block);
        }
    }
    Ok((r.channels, v))
}
