//! `.m4a` (and `.m4b`, `.mp4` with sound): AAC in an MP4 file (ISO/IEC 14496-14, 14496-3 1.6
//! for the AudioSpecificConfig in its `esds`), read in [`crate::stream`]'s shape with
//! [`crate::aac`]'s decoder and [`crate::mp4`]'s reader of the file.
//!
//! - The sound track: the first enabled `soun` track whose sample entry is `mp4a` with AAC in
//!   it (object type 0x40, or MPEG-2 AAC's 0x66-0x68); its AudioSpecificConfig from the esds
//!   (inside QuickTime's `wave` box too). An `mp4a` without an esds, or with no config in it, is
//!   taken as AAC-LC at the sample entry's rate and channels ([`Reader::guessed_config`]).
//!   Other sound (ALAC, AC-3, Opus or FLAC in MP4, MP3 in MP4, encrypted) is
//!   [`Error::Unsupported`], said by name.
//! - The samples: stsc, stsz or stz2, stco or co64, wherever the moov is (before or after the
//!   mdat); fragmented files (moov with mvex, then moof/traf/trun and their mdat, as DASH and
//!   streaming tools write) are read the same way.
//! - Time: every access unit is 1024 samples of what comes out, so the place of a time is the
//!   access unit `t / 1024` (stts is not needed to find it, and is not trusted to: muxers write
//!   deltas of 1023 and 1043 where the units are 1024). HE-AAC comes out as its AAC-LC core, at the
//!   core's rate (half), as `adts` does.
//! - Gapless: an edit list of one edit (after any empty ones) at rate 1 trims the start (its
//!   media time) and the end (its duration); without one that trims, iTunes' `iTunSMPB` (its
//!   priming and length) does. Other edit lists are not followed: the whole track plays. An empty
//!   edit (a delay) is not played as silence.
//! - A sample whose bytes are not in the file (cut, or a chunk offset that lies) is silence; the
//!   song ends after the last sample that is there. A sample that does not decode is silence and
//!   the time goes on ([`Reader::damaged`]). A sample that is a whole ADTS frame (some muxers
//!   leave the headers on) is read without its header.

use crate::aac::{self, Decoder};
use crate::mp4::{self, At, Index, Movie, Track};
use crate::Error;

/// Whether `b` is an MP4 file with a movie (wherever it is).
pub fn is_m4a(b: &[u8]) -> bool {
    mp4::is_iso(b) && mp4::top(b, b"moov", 1 << 16).is_some()
}

/// Why a sound track that is not AAC cannot be played.
fn not_aac(code: &[u8; 4], object_type: Option<u8>) -> Error {
    Error::Unsupported(match (code, object_type) {
        (b"mp4a", Some(0x69 | 0x6B)) | (b".mp3", _) => "MP4: its sound is MP3, not read from MP4 yet",
        (b"mp4a", Some(0xA5 | 0xA6)) => "MP4: its sound is AC-3 / E-AC-3, not read yet",
        (b"mp4a", _) => "MP4: its sound is MPEG-4 audio other than AAC",
        (b"alac", _) => "MP4: its sound is ALAC (Apple Lossless), not read yet",
        (b"enca", _) => "MP4: its sound is encrypted",
        (b"ac-3" | b"ec-3" | b"ac-4", _) => "MP4: its sound is AC-3 / E-AC-3, not read yet",
        (b"Opus", _) => "MP4: its sound is Opus in MP4, not read yet",
        (b"fLaC", _) => "MP4: its sound is FLAC in MP4, not read yet",
        (b"lpcm" | b"sowt" | b"twos" | b"in24" | b"in32" | b"fl32" | b"fl64", _) => "MP4: its sound is PCM in MP4, not read yet",
        _ => "MP4: its sound is in a codec not read here",
    })
}

/// An AudioSpecificConfig for AAC-LC at `rate` with `channels` (1 to 6, or 8), when the file
/// gives none: (object type 2, the rate's index, the channel configuration).
fn guessed_asc(rate: u32, channels: u32) -> Option<Vec<u8>> {
    let ri = crate::aac_tables::RATES.iter().position(|&r| r == rate)? as u8;
    let cc: u8 = match channels {
        1..=6 => channels as u8,
        8 => 7,
        _ => return None,
    };
    Some(vec![2 << 3 | ri >> 1, (ri & 1) << 7 | cc << 3])
}

/// The sound track to play: its place among the tracks, its AudioSpecificConfig, and whether
/// that was guessed.
fn choose(b: &[u8], m: &Movie) -> Result<(usize, Vec<u8>, bool), Error> {
    let mut sound: Vec<usize> = (0..m.tracks.len()).filter(|&i| &m.tracks[i].handler == b"soun" && m.tracks[i].entry.is_some()).collect();
    if sound.is_empty() {
        return Err(if m.tracks.iter().any(|t| &t.handler == b"vide") { Error::Unsupported("MP4: a video without sound") } else { Error::Bad("MP4: no sound track") });
    }
    // enabled tracks first, each kind in the file's order
    sound.sort_by_key(|&i| !m.tracks[i].enabled);
    let mut first_error = None;
    for &i in &sound {
        let Some(e) = m.tracks[i].entry else { continue };
        let snd = mp4::sound(b, &e);
        let found = if &e.kind == b"mp4a" { mp4::esds_box(b, &e).map(|x| mp4::esds(b, &x)) } else { None };
        let err = match (&e.kind, found) {
            (b"mp4a", Some(Some(d))) if matches!(d.object_type, 0x40 | 0x66..=0x68) && !d.config.is_empty() => match aac::config(&d.config) {
                Ok(_) => return Ok((i, d.config, false)),
                Err(e) => e,
            },
            (b"mp4a", Some(Some(d))) if !matches!(d.object_type, 0x40 | 0x66..=0x68) => not_aac(b"mp4a", Some(d.object_type)),
            // no esds, a damaged one, or no config in it: AAC-LC as the sample entry says
            (b"mp4a", _) => match guessed_asc(snd.rate, snd.channels) {
                Some(asc) => return Ok((i, asc, true)),
                None => Error::Bad("MP4: an AAC track without its config (esds), and a rate or channels that do not say one"),
            },
            (code, _) => not_aac(code, None),
        };
        first_error.get_or_insert(err);
    }
    Err(first_error.unwrap_or(Error::Bad("MP4: no sound track")))
}

/// The number in a `iTunSMPB` text: " 00000000 00000840 000001C4 0000000000ACxxxx ...": the
/// priming, the padding and the length (samples), hexadecimal.
fn smpb(b: &[u8], m: &Movie) -> Option<(u64, u64)> {
    let it = mp4::items(b, &m.moov).into_iter().find(|i| &i.key == b"----" && i.name.ends_with("iTunSMPB"))?;
    let text = String::from_utf8_lossy(b.get(it.value)?).into_owned();
    let words: Vec<u64> = text.split_whitespace().map(|w| u64::from_str_radix(w, 16).ok()).collect::<Option<_>>()?;
    (words.len() >= 4).then(|| (words[1], words[3]))
}

/// `v` at `from` a second, at `to` a second.
fn scale(v: u64, from: u32, to: u32) -> u64 {
    if from == 0 {
        return v;
    }
    (v as u128 * to as u128 / from as u128).min(u64::MAX as u128) as u64
}

/// The samples to drop at the start and how many to give then (None: to the end), at `rate` (what
/// comes out), by the track's edit list or iTunSMPB.
fn trims(b: &[u8], m: &Movie, t: &Track, rate: u32) -> (u64, Option<u64>) {
    let edits: Vec<&mp4::Edit> = t.edits.iter().skip_while(|e| e.media_time == -1).collect();
    let mut by_edit = (0, None);
    if edits.len() == 1 && edits[0].rate == 0x10000 && edits[0].media_time >= 0 && t.timescale > 0 {
        let e = edits[0];
        let len = (e.duration > 0 && m.timescale > 0).then(|| scale(e.duration, m.timescale, rate));
        by_edit = (scale(e.media_time as u64, t.timescale, rate), len);
    }
    if by_edit.0 == 0 {
        if let Some((priming, length)) = smpb(b, m) {
            // in samples of the track's own rate (HE-AAC's full rate): to the core's
            let from = if t.timescale > 0 { t.timescale } else { rate };
            return (scale(priming, from, rate), (length > 0).then(|| scale(length, from, rate)));
        }
    }
    by_edit
}

/// What the movie of an M4A says, for a music library (no sound decoded): `moov` is the bytes of
/// the movie box (from its header), `sidx` a segment index's when the file has one (a fragmented
/// file's length).
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub rate: u32,
    pub channels: u32,
    pub seconds: f64,
    /// The sound's sample entry (`mp4a`, `alac`, ...).
    pub codec: [u8; 4],
    /// None when it plays here, else why not.
    pub unplayable: Option<Error>,
}

pub fn head(moov: &[u8], sidx: Option<&[u8]>) -> Option<Head> {
    let bx = mp4::boxes(moov, 0, moov.len()).next().filter(|x| &x.kind == b"moov")?;
    let m = mp4::movie(moov, bx);
    let (i, asc, unplayable) = match choose(moov, &m) {
        Ok((i, asc, _)) => (i, Some(asc), None),
        Err(e) => {
            let i = m.tracks.iter().position(|t| &t.handler == b"soun" && t.entry.is_some())?;
            (i, None, Some(e))
        }
    };
    let t = &m.tracks[i];
    let e = t.entry?;
    let snd = mp4::sound(moov, &e);
    let (mut rate, mut channels) = (snd.rate, snd.channels);
    if let Some(c) = asc.as_deref().and_then(|a| aac::config(a).ok()) {
        rate = c.rate;
        channels = match (c.channel_config, &c.pce) {
            (0, Some(p)) => (p.front.len() + p.side.len() + p.back.len() + p.lfe.len()) as u32 + p.front.iter().chain(&p.side).chain(&p.back).filter(|x| x.0).count() as u32,
            (0, None) => channels,
            (cc, _) => [0, 1, 2, 3, 6, 6, 6, 8][cc as usize],
        };
    }
    let (_, by_edit) = if rate > 0 { trims(moov, &m, t, rate) } else { (0, None) };
    let mut seconds = match by_edit {
        Some(n) if rate > 0 => n as f64 / rate as f64,
        _ if t.timescale > 0 && t.duration > 0 && t.duration != u32::MAX as u64 && t.duration != u64::MAX => t.duration as f64 / t.timescale as f64,
        _ if m.timescale > 0 && m.duration > 0 && m.duration != u32::MAX as u64 && m.duration != u64::MAX => m.duration as f64 / m.timescale as f64,
        _ => 0.0,
    };
    if seconds == 0.0 && m.fragmented {
        if m.fragment_duration > 0 && m.timescale > 0 {
            seconds = m.fragment_duration as f64 / m.timescale as f64;
        } else if let Some(s) = sidx.and_then(|s| mp4::boxes(s, 0, s.len()).next().filter(|x| &x.kind == b"sidx").map(|x| mp4::sidx_seconds(s, &x))) {
            seconds = s;
        }
    }
    Some(Head { rate, channels, seconds, codec: e.kind, unplayable })
}

/// An M4A's AAC read an access unit at a time.
pub struct Reader {
    /// What comes out: the core's rate, and the channels as `aac` places them.
    pub rate: u32,
    pub channels: u32,
    /// Frames (a sample a channel) in the song, after the edit list's trims.
    pub total: u64,
    /// Access units whose sound was silence because they were damaged or not in the file.
    pub damaged: u64,
    /// SBR (HE-AAC) signalled or seen: the core alone is decoded.
    pub he_aac: bool,
    /// The track's ID.
    pub track: u32,
    /// Access units in the track, and those whose bytes are in the file (up to the last that is).
    pub samples: u64,
    pub in_file: u64,
    /// Samples dropped at the start (the encoder's priming, by the edit list or iTunSMPB).
    pub start_trim: u64,
    /// Samples (some) are in fragments.
    pub fragmented: bool,
    /// The file had no AudioSpecificConfig: AAC-LC by the sample entry was assumed.
    pub guessed_config: bool,
    index: Index,
    next: Option<At>,
    /// Frames given since the start (after the trim), and still to drop before the next given.
    given: u64,
    skip: u64,
    dec: Box<Decoder>,
}

impl Reader {
    pub fn open(b: &[u8]) -> Result<Reader, Error> {
        let Some(moov) = mp4::top(b, b"moov", usize::MAX) else {
            return Err(if mp4::top(b, b"moof", 1 << 16).is_some() { Error::Bad("MP4: fragments without their moov (a piece of a stream)") } else { Error::Bad("MP4 without a moov box (cut before its end, or never finished)") });
        };
        let m = mp4::movie(b, moov);
        let (ti, asc, guessed) = choose(b, &m)?;
        let t = &m.tracks[ti];
        let index = Index::of(b, t, &m);
        if index.count == 0 {
            return Err(Error::Bad(if m.fragmented { "MP4: fragmented, and no fragment of its sound found" } else { "MP4: its sound track has no samples" }));
        }
        // the samples there are: up to the last whose bytes are in the file
        let mut in_file = 0;
        let mut a = index.at(b, 0);
        while let Some(x) = a {
            if x.bytes(b).is_some() {
                in_file = x.k + 1;
            }
            a = index.after(b, x);
        }
        if in_file == 0 {
            return Err(Error::Bad("MP4: none of its sound is in the file (cut before it)"));
        }
        let dec = Box::new(Decoder::from_config(&asc)?);
        let rate = dec.rate;
        let mut r = Reader {
            rate,
            channels: 0,
            total: 0,
            damaged: 0,
            he_aac: dec.sbr,
            track: t.id,
            samples: index.count,
            in_file,
            start_trim: 0,
            fragmented: index.fragment_samples > 0,
            guessed_config: guessed,
            next: index.at(b, 0),
            index,
            given: 0,
            skip: 0,
            dec,
        };
        // the channels: by the config, else by the first units (a program config element in
        // them); the first unit decoded in any case, for SBR seen in it (implicit HE-AAC)
        let mut a = r.next;
        let mut tried = 0;
        while let Some(x) = a {
            if tried >= 16 || (tried > 0 && r.dec.channels() > 0) {
                break;
            }
            if let Some(au) = x.bytes(b) {
                let _ = r.dec.decode(strip_adts(au));
            }
            tried += 1;
            a = r.index.after(b, x);
        }
        if r.dec.channels() == 0 {
            r.dec.force_stereo();
        }
        r.channels = r.dec.channels();
        r.he_aac |= r.dec.sbr;
        r.dec.reset();
        r.dec.census = aac::Census::default();
        let frames = in_file * 1024;
        let (start, len) = trims(b, &m, t, rate);
        r.start_trim = start.min(frames);
        let left = frames - r.start_trim;
        r.total = len.map_or(left, |l| l.min(left));
        r.skip = r.start_trim;
        Ok(r)
    }

    /// One access unit's sound in the stream's channels; None when it is damaged or not there.
    fn decode(&mut self, b: &[u8], a: At) -> Option<Vec<f32>> {
        let au = a.bytes(b)?;
        let v = self.dec.decode(strip_adts(au)).ok()?;
        self.he_aac |= self.dec.sbr;
        let want = 1024 * self.channels as usize;
        (v.len() == want).then_some(v)
    }

    /// The next block of sound (an access unit's), or None at the end. A damaged unit is silence.
    pub fn next(&mut self, b: &[u8]) -> Option<Result<Vec<f32>, Error>> {
        let ch = self.channels as usize;
        loop {
            if self.given >= self.total {
                return None;
            }
            let a = self.next?;
            if a.k >= self.in_file {
                return None;
            }
            self.next = self.index.after(b, a);
            let pcm = match self.decode(b, a) {
                Some(v) => v,
                None => {
                    self.damaged += 1;
                    self.dec.reset();
                    vec![0.0; 1024 * ch]
                }
            };
            let n = pcm.len() / ch;
            let drop = self.skip.min(n as u64) as usize;
            self.skip -= drop as u64;
            let keep = ((n - drop) as u64).min(self.total - self.given) as usize;
            self.given += keep as u64;
            if keep > 0 {
                return Some(Ok(if drop == 0 && keep == n { pcm } else { pcm[drop * ch..(drop + keep) * ch].to_vec() }));
            }
        }
    }

    /// Moves to frame `frame` (after the start's trim): the unit before the one holding it is
    /// decoded and dropped (so the overlap is as it was), and the samples before it in its unit
    /// are dropped. Where the next block starts: the frame asked for; past the end, the end.
    pub fn seek(&mut self, b: &[u8], frame: u64) -> u64 {
        let target = frame.min(self.total);
        let media = target + self.start_trim;
        let k = media / 1024;
        self.dec.reset();
        if target >= self.total || k >= self.in_file {
            self.next = None;
            self.given = self.total;
            self.skip = 0;
            return self.total;
        }
        if k > 0 {
            if let Some(p) = self.index.at(b, k - 1) {
                if self.decode(b, p).is_none() {
                    self.dec.reset();
                }
            }
        }
        self.next = self.index.at(b, k);
        self.skip = media - k * 1024;
        self.given = target;
        target
    }

    /// What the units decoded so far used.
    pub fn census(&self) -> &aac::Census {
        &self.dec.census
    }
}

/// An access unit that is a whole ADTS frame of one block (some muxers leave the header on):
/// the raw data block inside it; else the unit as it is.
fn strip_adts(au: &[u8]) -> &[u8] {
    match aac::header(au, 0) {
        Some(h) if h.len == au.len() && h.blocks == 1 && au.len() > h.head_len() => &au[h.head_len()..],
        _ => au,
    }
}

/// Decodes a whole M4A (for tests and short sounds): rate, channels, samples interleaved.
pub fn decode(b: &[u8]) -> Result<(u32, u32, Vec<f32>), Error> {
    let mut r = Reader::open(b)?;
    let mut out = Vec::new();
    while let Some(block) = r.next(b) {
        out.extend(block?);
    }
    Ok((r.rate, r.channels, out))
}
