//! The ISO base media file format (ISO/IEC 14496-12) and MP4 (14496-14), read from their
//! specifications: boxes, the movie and its tracks (mvhd, tkhd, mdhd, hdlr, edts/elst), sample
//! entries (14496-12 12.2.3 audio, 12.1.3 visual; QuickTime's sound description versions 1 and 2
//! and its `wave` box), MPEG-4's elementary stream descriptor (`esds`, 14496-1 7.2.6), where every
//! sample is (stsc, stsz or stz2, stco or co64; and fragments: mvex/trex, moof/traf/tfhd/tfdt/trun,
//! 8.8), and iTunes-style metadata (moov/udta/meta/ilst) with QuickTime's older `©xxx` text atoms.
//!
//! The one reader of MP4 in Phai: `m4a` plays AAC from it, phai-video reads its tracks with it
//! (phai-video depends on phai-audio, as a video player needs sound anyway; the other way round
//! would make a music player carry a video decoder).
//!
//! What it does with files that are not as they should be (no panic on any input, nothing
//! allocated by what a header claims):
//! - A box of size 0 runs to the end of what holds it; size 1 has a 64-bit size after its type.
//!   A box longer than what holds it (a cut file, or a size that lies) is taken to end there and
//!   is the last read in it; a size smaller than its header ends the reading of that level.
//! - Every table's count is cut to the entries its box holds. A fixed sample size claims nothing
//!   that is checked, so samples are never more than the file's bytes (each sample at least a byte
//!   of it), nor more than the chunks hold.
//! - Nothing here is a list as long as the samples: the place of sample `k` is found from the
//!   tables in the file (stsc's groups and the fragments' runs, each held once), and the next
//!   sample's from the one before in constant time.

use std::ops::Range;

/// A box: its type and where its header, its data and its end are in the bytes read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bx {
    pub kind: [u8; 4],
    pub at: usize,
    pub data: usize,
    pub end: usize,
}

impl Bx {
    pub fn range(&self) -> Range<usize> {
        self.data..self.end
    }

    /// Its children (for a box that holds boxes from `skip` bytes into its data).
    pub fn children<'a>(&self, b: &'a [u8], skip: usize) -> Boxes<'a> {
        boxes(b, self.data.saturating_add(skip), self.end)
    }

    /// The first child of type `kind`.
    pub fn child(&self, b: &[u8], kind: &[u8; 4]) -> Option<Bx> {
        self.children(b, 0).find(|x| &x.kind == kind)
    }

    /// A full box's version (its first byte).
    pub fn version(&self, b: &[u8]) -> u8 {
        if self.data < self.end {
            b.get(self.data).copied().unwrap_or(0)
        } else {
            0
        }
    }

    /// A full box's flags (24 bits after the version).
    pub fn flags(&self, b: &[u8]) -> u32 {
        if self.data + 4 <= self.end {
            u32at(b, self.data) & 0x00FF_FFFF
        } else {
            0
        }
    }
}

/// The boxes one after another in `[at, end)`.
#[derive(Debug, Clone)]
pub struct Boxes<'a> {
    b: &'a [u8],
    at: usize,
    end: usize,
}

/// The boxes in `b[s..e]` (`e` cut to the bytes there are).
pub fn boxes(b: &[u8], s: usize, e: usize) -> Boxes<'_> {
    let end = e.min(b.len());
    Boxes { b, at: s.min(end), end }
}

impl Iterator for Boxes<'_> {
    type Item = Bx;

    fn next(&mut self) -> Option<Bx> {
        let (b, at, end) = (self.b, self.at, self.end);
        if at.checked_add(8)? > end {
            return None;
        }
        let size32 = u32at(b, at) as u64;
        let kind = [b[at + 4], b[at + 5], b[at + 6], b[at + 7]];
        let (size, head) = match size32 {
            1 => {
                if at + 16 > end {
                    self.at = end;
                    return None;
                }
                (u64at(b, at + 8), 16u64)
            }
            0 => ((end - at) as u64, 8),
            n => (n, 8),
        };
        if size < head {
            // a size smaller than its own header: nothing after it can be found
            self.at = end;
            return None;
        }
        let room = (end - at) as u64;
        let len = if size > room {
            // longer than what holds it: cut there, and the last of this level
            self.at = end;
            room
        } else {
            self.at = at + size as usize;
            size
        };
        Some(Bx { kind, at, data: at + head as usize, end: at + len as usize })
    }
}

pub fn u16at(b: &[u8], at: usize) -> u16 {
    b.get(at..at.wrapping_add(2)).map_or(0, |x| u16::from_be_bytes([x[0], x[1]]))
}

pub fn u32at(b: &[u8], at: usize) -> u32 {
    b.get(at..at.wrapping_add(4)).map_or(0, |x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
}

pub fn u64at(b: &[u8], at: usize) -> u64 {
    b.get(at..at.wrapping_add(8)).map_or(0, |x| u64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]))
}

/// The top-level boxes that may begin an ISO file (or a cut piece of one).
const FIRST_BOXES: [&[u8; 4]; 10] = [b"ftyp", b"moov", b"mdat", b"free", b"skip", b"wide", b"styp", b"pdin", b"sidx", b"moof"];

/// Whether `b` begins as an ISO base media file (MP4, M4A, MOV, 3GP): its first box is one of
/// those a file begins with, its size possible.
pub fn is_iso(b: &[u8]) -> bool {
    let Some(kind) = b.get(4..8) else { return false };
    let size = u32at(b, 0);
    FIRST_BOXES.iter().any(|k| &k[..] == kind) && (size == 0 || size == 1 || size >= 8)
}

/// The first top-level box of type `kind`, looked for among at most `most` boxes.
pub fn top(b: &[u8], kind: &[u8; 4], most: usize) -> Option<Bx> {
    boxes(b, 0, b.len()).take(most).find(|x| &x.kind == kind)
}

/// The box at the end of `path` (each a child of the one before) under `from`.
pub fn path(b: &[u8], from: &Bx, path: &[&[u8; 4]]) -> Option<Bx> {
    let mut at = *from;
    for k in path {
        at = at.child(b, k)?;
    }
    Some(at)
}

// ---------------------------------------------------------------- the movie and its tracks

/// One entry of an edit list (8.6.6): how long it lasts (the movie's timescale), where in the
/// media it starts (the track's; -1 is an empty edit), its rate (16.16).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edit {
    pub duration: u64,
    pub media_time: i64,
    pub rate: i32,
}

/// What a track fragment takes when it does not say (mvex/trex, 8.8.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Defaults {
    pub description: u32,
    pub duration: u32,
    pub size: u32,
    pub flags: u32,
}

/// A track (trak).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: u32,
    /// tkhd's track_enabled flag.
    pub enabled: bool,
    /// hdlr's handler type: `soun`, `vide`, `text`, `sbtl`, `subt`, `hint`...
    pub handler: [u8; 4],
    pub timescale: u32,
    pub duration: u64,
    /// ISO 639-2/T, three letters (`und` when not said).
    pub language: String,
    /// The first sample entry (stsd), and how many there are.
    pub entry: Option<Bx>,
    pub entries: u32,
    /// The edit list (at most [`EDITS_MOST`] read).
    pub edits: Vec<Edit>,
    pub stbl: Option<Bx>,
    pub defaults: Defaults,
    pub trak: Bx,
}

/// The most edit list entries read; a longer list is damaged or made to be (none is honoured).
pub const EDITS_MOST: usize = 256;

/// The movie (moov).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Movie {
    pub timescale: u32,
    pub duration: u64,
    pub tracks: Vec<Track>,
    /// mvex is there: samples are (also) in fragments after the moov.
    pub fragmented: bool,
    /// mehd's fragment_duration (the movie's timescale), 0 when not said.
    pub fragment_duration: u64,
    pub moov: Bx,
}

/// The most tracks read (a file with more is damaged or made to be).
const TRACKS_MOST: usize = 1024;

/// Reads the movie box `moov` (found in `b`, which need not be the whole file).
pub fn movie(b: &[u8], moov: Bx) -> Movie {
    let mut m = Movie { timescale: 0, duration: 0, tracks: Vec::new(), fragmented: false, fragment_duration: 0, moov };
    if let Some(h) = moov.child(b, b"mvhd") {
        let s = h.data;
        (m.timescale, m.duration) = if h.version(b) == 1 { (u32at(b, s + 20), u64at(b, s + 24)) } else { (u32at(b, s + 12), u32at(b, s + 16) as u64) };
    }
    let mut trex = Vec::new();
    if let Some(mvex) = moov.child(b, b"mvex") {
        m.fragmented = true;
        for x in mvex.children(b, 0).take(TRACKS_MOST) {
            match &x.kind {
                b"mehd" => m.fragment_duration = if x.version(b) == 1 { u64at(b, x.data + 4) } else { u32at(b, x.data + 4) as u64 },
                b"trex" if x.data + 24 <= x.end => {
                    let s = x.data + 4;
                    trex.push((u32at(b, s), Defaults { description: u32at(b, s + 4), duration: u32at(b, s + 8), size: u32at(b, s + 12), flags: u32at(b, s + 16) }));
                }
                _ => {}
            }
        }
    }
    for t in moov.children(b, 0).filter(|x| &x.kind == b"trak").take(TRACKS_MOST) {
        let mut tr = Track { id: 0, enabled: true, handler: *b"\0\0\0\0", timescale: 0, duration: 0, language: "und".into(), entry: None, entries: 0, edits: Vec::new(), stbl: None, defaults: Defaults::default(), trak: t };
        if let Some(h) = t.child(b, b"tkhd") {
            tr.id = u32at(b, h.data + if h.version(b) == 1 { 20 } else { 12 });
            tr.enabled = h.flags(b) & 1 != 0;
        }
        if let Some(e) = path(b, &t, &[b"edts", b"elst"]) {
            let v1 = e.version(b) == 1;
            let each = if v1 { 20 } else { 12 };
            let n = (u32at(b, e.data + 4) as usize).min(e.end.saturating_sub(e.data + 8) / each);
            if n <= EDITS_MOST {
                for i in 0..n {
                    let p = e.data + 8 + i * each;
                    tr.edits.push(if v1 {
                        Edit { duration: u64at(b, p), media_time: u64at(b, p + 8) as i64, rate: u32at(b, p + 16) as i32 }
                    } else {
                        Edit { duration: u32at(b, p) as u64, media_time: u32at(b, p + 4) as i32 as i64, rate: u32at(b, p + 8) as i32 }
                    });
                }
            }
        }
        if let Some(md) = t.child(b, b"mdia") {
            if let Some(h) = md.child(b, b"mdhd") {
                let s = h.data;
                let v1 = h.version(b) == 1;
                (tr.timescale, tr.duration) = if v1 { (u32at(b, s + 20), u64at(b, s + 24)) } else { (u32at(b, s + 12), u32at(b, s + 16) as u64) };
                // the language: three 5-bit letters (ISO 639-2/T) past 0x60
                let lang = u16at(b, s + if v1 { 32 } else { 20 });
                if lang != 0 && h.end >= s + if v1 { 34 } else { 22 } {
                    let l: String = (0..3).map(|i| (((lang >> (10 - 5 * i)) & 31) as u8 + 0x60) as char).collect();
                    if l.chars().all(|c| c.is_ascii_lowercase()) {
                        tr.language = l;
                    }
                }
            }
            if let Some(h) = md.child(b, b"hdlr") {
                if h.data + 12 <= h.end {
                    tr.handler = [b[h.data + 8], b[h.data + 9], b[h.data + 10], b[h.data + 11]];
                }
            }
            if let Some(stbl) = path(b, &md, &[b"minf", b"stbl"]) {
                if let Some(sd) = stbl.child(b, b"stsd") {
                    tr.entries = u32at(b, sd.data + 4);
                    tr.entry = sd.children(b, 8).next();
                }
                tr.stbl = Some(stbl);
            }
        }
        tr.defaults = trex.iter().find(|(id, _)| *id == tr.id).map(|x| x.1).unwrap_or_default();
        m.tracks.push(tr);
    }
    m
}

/// A sound sample entry's fields (14496-12 12.2.3; QuickTime's versions 1 and 2): channels,
/// bits a sample, the rate (whole samples a second; a 16.16 field cannot say more than 65535), and
/// where its boxes (esds, wave, ...) begin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sound {
    pub channels: u32,
    pub bits: u32,
    pub rate: u32,
    pub boxes_at: usize,
}

/// Whether a box header that could be real is at `at` inside `[at, end)`: a size that fits and a
/// type of printable letters (or QuickTime's ©).
fn plausible_box(b: &[u8], at: usize, end: usize) -> bool {
    if at + 8 > end {
        return at == end;
    }
    let size = u32at(b, at) as usize;
    (size >= 8 && at + size <= end) && b[at + 4..at + 8].iter().all(|&c| c.is_ascii_alphanumeric() || c == b' ' || c == 0xA9 || c == b'-' || c == b'.')
}

pub fn sound(b: &[u8], e: &Bx) -> Sound {
    let s = e.data;
    let version = u16at(b, s + 8);
    let mut snd = Sound { channels: u16at(b, s + 16) as u32, bits: u16at(b, s + 18) as u32, rate: u32at(b, s + 24) >> 16, boxes_at: s + 28 };
    match version {
        // QuickTime's version 1: four more fields (ISO's AudioSampleEntryV1 has none: its boxes
        // follow at once, so where they are is what decides)
        1 if plausible_box(b, s + 44, e.end) && !plausible_box(b, s + 28, e.end) => snd.boxes_at = s + 44,
        1 if plausible_box(b, s + 44, e.end) && plausible_box(b, s + 28, e.end) => {
            // both could be: the one whose first box is a known kind
            let k = b.get(s + 32..s + 36).unwrap_or(b"????");
            if !matches!(k, b"esds" | b"wave" | b"chan" | b"srat" | b"btrt" | b"chnl" | b"dOps" | b"dfLa" | b"alac" | b"dac3" | b"dec3") {
                snd.boxes_at = s + 44;
            }
        }
        2 => {
            snd.boxes_at = s + 64;
            let rate = f64::from_bits(u64at(b, s + 32));
            snd.rate = if rate.is_finite() && rate > 0.0 && rate < 10_000_000.0 { rate.round() as u32 } else { 0 };
            snd.channels = u32at(b, s + 40);
            snd.bits = u32at(b, s + 48);
        }
        _ => {}
    }
    snd.boxes_at = snd.boxes_at.min(e.end);
    snd
}

/// The `esds` box of a sound sample entry: among its boxes, or in QuickTime's `wave` box.
pub fn esds_box(b: &[u8], e: &Bx) -> Option<Bx> {
    let s = sound(b, e);
    let mut kids = boxes(b, s.boxes_at, e.end);
    kids.find_map(|x| match &x.kind {
        b"esds" => Some(x),
        b"wave" => x.child(b, b"esds"),
        _ => None,
    })
}

/// What an elementary stream descriptor says (14496-1 7.2.6.5, 7.2.6.6).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Esds {
    /// objectTypeIndication: 0x40 MPEG-4 audio (AAC and the rest, by the config), 0x66-0x68
    /// MPEG-2 AAC Main, LC, SSR; 0x69 and 0x6B MPEG-1/2 audio (MP3).
    pub object_type: u8,
    pub stream_type: u8,
    pub max_bitrate: u32,
    pub avg_bitrate: u32,
    /// DecoderSpecificInfo: for AAC, the AudioSpecificConfig. Empty when not there.
    pub config: Vec<u8>,
}

/// A descriptor's tag and its body's range (its size in up to four bytes of seven bits).
fn descriptor(b: &[u8], at: usize, end: usize) -> Option<(u8, usize, usize)> {
    let tag = *b.get(at)?;
    let mut size = 0usize;
    let mut p = at + 1;
    for _ in 0..4 {
        if p >= end {
            return None;
        }
        let c = *b.get(p)?;
        p += 1;
        size = size << 7 | (c & 0x7F) as usize;
        if c & 0x80 == 0 {
            break;
        }
    }
    // a size longer than what holds it is cut to it
    Some((tag, p, p.saturating_add(size).min(end)))
}

/// An `esds` box's descriptors (after its version and flags).
pub fn esds(b: &[u8], x: &Bx) -> Option<Esds> {
    let end = x.end.min(b.len());
    let (mut tag, mut s, mut e) = descriptor(b, x.data + 4, end)?;
    if tag == 0x03 {
        // ES_Descriptor: ES_ID, flags, and what the flags say follows
        let flags = *b.get(s + 2)?;
        let mut p = s + 3;
        if flags & 0x80 != 0 {
            p += 2; // dependsOn_ES_ID
        }
        if flags & 0x40 != 0 {
            p += 1 + *b.get(p)? as usize; // URL
        }
        if flags & 0x20 != 0 {
            p += 2; // OCR_ES_Id
        }
        // the DecoderConfigDescriptor among the descriptors inside
        let mut found = None;
        while p < e {
            let (t, ds, de) = descriptor(b, p, e)?;
            if t == 0x04 {
                found = Some((t, ds, de));
                break;
            }
            if de <= p {
                break;
            }
            p = de;
        }
        (tag, s, e) = found?;
    }
    if tag != 0x04 || s + 13 > e {
        return None;
    }
    let mut out = Esds { object_type: b[s], stream_type: b[s + 1] >> 2, max_bitrate: u32at(b, s + 5), avg_bitrate: u32at(b, s + 9), config: Vec::new() };
    let mut p = s + 13;
    while p < e {
        let Some((t, ds, de)) = descriptor(b, p, e) else { break };
        if t == 0x05 {
            out.config = b[ds..de].to_vec();
            break;
        }
        if de <= p {
            break;
        }
        p = de;
    }
    Some(out)
}

// ---------------------------------------------------------------- where the samples are

/// Where sample sizes come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sizes {
    /// Every sample this size.
    Fixed(u32),
    /// A table of `bits`-bit sizes (32 for stsz; 4, 8 or 16 for stz2) at `at`, `n` entries.
    Table { at: usize, bits: u8, n: u64 },
    /// One field of each of trun's entries: at `at`, every `stride` bytes, `n` entries.
    Stride { at: usize, stride: usize, n: u64 },
}

impl Sizes {
    fn get(&self, b: &[u8], i: u64) -> u32 {
        match *self {
            Sizes::Fixed(s) => s,
            Sizes::Table { at, bits, n } if i < n => {
                let i = i as usize;
                match bits {
                    32 => u32at(b, at + i * 4),
                    16 => u16at(b, at + i * 2) as u32,
                    8 => b.get(at + i).copied().unwrap_or(0) as u32,
                    _ => b.get(at + i / 2).map_or(0, |&c| if i.is_multiple_of(2) { c >> 4 } else { c & 15 } as u32),
                }
            }
            Sizes::Stride { at, stride, n } if i < n => u32at(b, at + i as usize * stride),
            _ => 0,
        }
    }

    /// The sizes of entries `from..to` added.
    fn sum(&self, b: &[u8], from: u64, to: u64) -> u64 {
        match *self {
            Sizes::Fixed(s) => to.saturating_sub(from).saturating_mul(s as u64),
            _ => (from..to).map(|i| self.get(b, i) as u64).fold(0, u64::saturating_add),
        }
    }
}

/// A part of a track's samples: a run of stsc's chunks with as many samples each, or a track
/// fragment's run (trun) of samples back to back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Chunks { first: u64, count: u64, first_chunk: u64, per: u64 },
    Run { first: u64, count: u64, offset: u64, sizes: Sizes },
}

impl Part {
    fn first(&self) -> u64 {
        match *self {
            Part::Chunks { first, .. } | Part::Run { first, .. } => first,
        }
    }
    fn count(&self) -> u64 {
        match *self {
            Part::Chunks { count, .. } | Part::Run { count, .. } => count,
        }
    }
}

/// A sample found: its number, where its bytes are, how many, and the part it is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub k: u64,
    pub offset: u64,
    pub size: u32,
    part: usize,
}

impl At {
    /// Its bytes in `b`, when all of them are there.
    pub fn bytes<'a>(&self, b: &'a [u8]) -> Option<&'a [u8]> {
        let s = usize::try_from(self.offset).ok()?;
        b.get(s..s.checked_add(self.size as usize)?)
    }
}

/// Where each sample of a track is: its sample tables, then its fragments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    parts: Vec<Part>,
    /// stco (4 bytes an entry) or co64 (8): where, how many, how wide.
    chunks: (usize, u64, bool),
    sizes: Sizes,
    /// Samples in all.
    pub count: u64,
    /// Samples in fragments (moof) among them.
    pub fragment_samples: u64,
    /// Track fragments of this track that could not be read whole (a run cut or lying).
    pub damaged_fragments: u64,
}

/// The most fragments' runs held (each is a few dozen bytes of the file at least, so a file with
/// more is made to be; past it the rest is not read).
const RUNS_MOST: usize = 1 << 20;

impl Index {
    fn chunk_offset(&self, b: &[u8], c: u64) -> Option<u64> {
        let (at, n, wide) = self.chunks;
        if c >= n {
            return None;
        }
        Some(if wide { u64at(b, at + c as usize * 8) } else { u32at(b, at + c as usize * 4) as u64 })
    }

    /// The tables of `t` (stsc, stsz or stz2, stco or co64) and, when `whole` is the whole file,
    /// the fragments after the movie. `b` is the file (offsets are the file's).
    pub fn of(b: &[u8], t: &Track, movie: &Movie) -> Index {
        // every sample takes at least a byte of the file: no more samples than bytes
        let mut ix = Index::tables(b, t, b.len() as u64);
        if movie.fragmented && movie.moov.end <= b.len() {
            ix.fragments(b, t, movie);
        }
        ix
    }

    /// The sample tables of `t` alone, when `b` holds the movie box but not the file around it
    /// (a reader that streams the file: phai-video's `demux`). `file_len` is the file's length:
    /// every sample takes at least a byte of it, so no more samples than that are counted (as
    /// [`Index::of`] counts no more than the bytes it is given). The offsets [`Index::at`] gives
    /// are the file's (as the tables say them), not places in `b`, so `At::bytes(b)` is not for
    /// them; fragments are not read here (they are not in `b`).
    pub fn of_tables(b: &[u8], t: &Track, file_len: u64) -> Index {
        Index::tables(b, t, file_len)
    }

    fn tables(b: &[u8], t: &Track, most: u64) -> Index {
        let mut ix = Index { parts: Vec::new(), chunks: (0, 0, false), sizes: Sizes::Fixed(0), count: 0, fragment_samples: 0, damaged_fragments: 0 };
        if let Some(stbl) = t.stbl {
            let mut n_sizes = 0u64;
            if let Some(x) = stbl.child(b, b"stsz") {
                let fixed = u32at(b, x.data + 4);
                let n = u32at(b, x.data + 8) as u64;
                if fixed != 0 {
                    ix.sizes = Sizes::Fixed(fixed);
                    n_sizes = n.min(most / fixed as u64);
                } else {
                    let n = n.min(x.end.saturating_sub(x.data + 12) as u64 / 4);
                    ix.sizes = Sizes::Table { at: x.data + 12, bits: 32, n };
                    n_sizes = n;
                }
            } else if let Some(x) = stbl.child(b, b"stz2") {
                let bits = b.get(x.data + 7).copied().unwrap_or(0);
                if matches!(bits, 4 | 8 | 16) {
                    let room = x.end.saturating_sub(x.data + 12) as u64 * 8 / bits as u64;
                    let n = (u32at(b, x.data + 8) as u64).min(room);
                    ix.sizes = Sizes::Table { at: x.data + 12, bits, n };
                    n_sizes = n;
                }
            }
            let n_sizes = n_sizes.min(most);
            if let Some(x) = stbl.child(b, b"stco") {
                ix.chunks = (x.data + 8, (u32at(b, x.data + 4) as u64).min(x.end.saturating_sub(x.data + 8) as u64 / 4), false);
            } else if let Some(x) = stbl.child(b, b"co64") {
                ix.chunks = (x.data + 8, (u32at(b, x.data + 4) as u64).min(x.end.saturating_sub(x.data + 8) as u64 / 8), true);
            }
            if let Some(x) = stbl.child(b, b"stsc") {
                let n = (u32at(b, x.data + 4) as usize).min(x.end.saturating_sub(x.data + 8) / 12);
                let n_chunks = ix.chunks.1;
                let mut sample = 0u64;
                for i in 0..n {
                    if sample >= n_sizes {
                        break;
                    }
                    let p = x.data + 8 + i * 12;
                    let first_chunk = (u32at(b, p) as u64).saturating_sub(1);
                    let per = u32at(b, p + 4) as u64;
                    let next = if i + 1 < n { (u32at(b, p + 12) as u64).saturating_sub(1).min(n_chunks) } else { n_chunks };
                    if next <= first_chunk {
                        // first_chunk must grow, and name a chunk there is: the rest is damaged
                        break;
                    }
                    if per == 0 {
                        continue;
                    }
                    // a group may not start before the last one ended (chunks counted once)
                    if let Some(Part::Chunks { first_chunk: f0, count: c0, per: p0, .. }) = ix.parts.last() {
                        if first_chunk < f0 + c0.div_ceil(*p0) {
                            break;
                        }
                    }
                    let count = (next - first_chunk).saturating_mul(per).min(n_sizes - sample);
                    ix.parts.push(Part::Chunks { first: sample, count, first_chunk, per });
                    sample += count;
                }
                ix.count = sample;
            }
        }
        ix
    }

    /// The track fragments of `t` in the top-level moof boxes after the movie (8.8).
    fn fragments(&mut self, b: &[u8], t: &Track, movie: &Movie) {
        let most = b.len() as u64;
        for moof in boxes(b, movie.moov.end, b.len()).filter(|x| &x.kind == b"moof") {
            // the first track fragment's data starts at the moof by default; each after at the
            // end of the one before's data
            let mut base_next = moof.at as u64;
            for traf in moof.children(b, 0).filter(|x| &x.kind == b"traf") {
                let Some(tfhd) = traf.child(b, b"tfhd") else { continue };
                let fl = tfhd.flags(b);
                let mut p = tfhd.data + 8;
                let id = u32at(b, tfhd.data + 4);
                let mut d = t.defaults;
                let base = if fl & 0x1 != 0 {
                    p += 8;
                    u64at(b, p - 8)
                } else if fl & 0x20000 != 0 {
                    moof.at as u64
                } else {
                    base_next
                };
                for (bit, field) in [(0x2, &mut d.description), (0x8, &mut d.duration), (0x10, &mut d.size), (0x20, &mut d.flags)] {
                    if fl & bit != 0 {
                        *field = u32at(b, p);
                        p += 4;
                    }
                }
                if p > tfhd.end {
                    self.damaged_fragments += (id == t.id) as u64;
                    continue;
                }
                let mut at = base;
                for trun in traf.children(b, 0).filter(|x| &x.kind == b"trun") {
                    let fl = trun.flags(b);
                    let mut q = trun.data + 8;
                    let claimed = u32at(b, trun.data + 4) as u64;
                    if fl & 0x1 != 0 {
                        at = base.saturating_add_signed(u32at(b, q) as i32 as i64);
                        q += 4;
                    }
                    if fl & 0x4 != 0 {
                        q += 4;
                    }
                    let fields = [0x100, 0x200, 0x400, 0x800].iter().filter(|&&f| fl & f != 0).count();
                    let stride = 4 * fields;
                    let field_at = |f: u32| q + 4 * [0x100, 0x200, 0x400, 0x800].iter().take_while(|&&g| g != f).filter(|&&g| fl & g != 0).count();
                    let room = if stride > 0 { trun.end.saturating_sub(q) as u64 / stride as u64 } else { u64::MAX };
                    let count = claimed.min(room).min(most.saturating_sub(self.count));
                    if count < claimed || q > trun.end {
                        self.damaged_fragments += (id == t.id) as u64;
                    }
                    let sizes = if fl & 0x200 != 0 { Sizes::Stride { at: field_at(0x200), stride, n: count } } else { Sizes::Fixed(d.size) };
                    // where this run's data ends: its sizes added (each read once, here)
                    let bytes = sizes.sum(b, 0, count);
                    if id == t.id && count > 0 && q <= trun.end {
                        if self.parts.len() >= RUNS_MOST {
                            return;
                        }
                        self.parts.push(Part::Run { first: self.count, count, offset: at, sizes });
                        self.count += count;
                        self.fragment_samples += count;
                    }
                    at = at.saturating_add(bytes);
                }
                base_next = at;
            }
        }
    }

    /// Sample `k`: where it is.
    pub fn at(&self, b: &[u8], k: u64) -> Option<At> {
        if k >= self.count {
            return None;
        }
        let part = self.parts.partition_point(|p| p.first() + p.count() <= k);
        let p = *self.parts.get(part)?;
        match p {
            Part::Chunks { first, first_chunk, per, .. } => {
                let into = k - first;
                let chunk = first_chunk + into / per;
                let in_chunk = into % per;
                let offset = self.chunk_offset(b, chunk)?.saturating_add(self.sizes.sum(b, k - in_chunk, k));
                Some(At { k, offset, size: self.sizes.get(b, k), part })
            }
            Part::Run { first, offset, sizes, .. } => Some(At { k, offset: offset.saturating_add(sizes.sum(b, 0, k - first)), size: sizes.get(b, k - first), part }),
        }
    }

    /// The sample after `a`.
    pub fn after(&self, b: &[u8], a: At) -> Option<At> {
        let k = a.k + 1;
        if k >= self.count {
            return None;
        }
        let p = *self.parts.get(a.part)?;
        if k >= p.first() + p.count() {
            return self.at(b, k);
        }
        match p {
            Part::Chunks { first, first_chunk, per, .. } => {
                let into = k - first;
                let offset = if into.is_multiple_of(per) { self.chunk_offset(b, first_chunk + into / per)? } else { a.offset.saturating_add(a.size as u64) };
                Some(At { k, offset, size: self.sizes.get(b, k), part: a.part })
            }
            Part::Run { first, sizes, .. } => Some(At { k, offset: a.offset.saturating_add(a.size as u64), size: sizes.get(b, k - first), part: a.part }),
        }
    }
}

/// stts (8.6.1.2): (sample count, delta) entries, as many as its box holds.
pub fn stts(b: &[u8], stbl: Bx) -> impl Iterator<Item = (u32, u32)> + '_ {
    let (at, n) = match stbl.child(b, b"stts") {
        Some(x) => (x.data + 8, (u32at(b, x.data + 4) as usize).min(x.end.saturating_sub(x.data + 8) / 8)),
        None => (0, 0),
    };
    (0..n).map(move |i| (u32at(b, at + i * 8), u32at(b, at + i * 8 + 4)))
}

/// The samples stts gives a time to, in all, and the time they add up to (the track's timescale).
pub fn stts_total(b: &[u8], stbl: &Bx) -> (u64, u64) {
    stts(b, *stbl).fold((0u64, 0u64), |(n, t), (c, d)| (n.saturating_add(c as u64), t.saturating_add(c as u64 * d as u64)))
}

// ---------------------------------------------------------------- metadata

/// One item of iTunes-style metadata (moov/udta/meta/ilst), or a QuickTime `©xxx` text atom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Its key: `©nam`, `©ART`, `trkn`, `covr`... (`----` for a free-form one).
    pub key: [u8; 4],
    /// For `----`: `mean:name` (`com.apple.iTunes:iTunSMPB`).
    pub name: String,
    /// The data box's type: 1 UTF-8, 2 UTF-16 (big-endian), 13 JPEG, 14 PNG, 21 a signed
    /// big-endian integer, 0 as the key implies; QuickTime text atoms are given as 1.
    pub kind: u32,
    /// Where its value is.
    pub value: Range<usize>,
}

/// The most metadata items read.
const ITEMS_MOST: usize = 4096;

/// The metadata of the movie `moov`: its ilst's items (each with its first data box), else (or
/// besides) QuickTime's text atoms in moov/udta.
pub fn items(b: &[u8], moov: &Bx) -> Vec<Item> {
    let mut out = Vec::new();
    let udta = moov.child(b, b"udta");
    // meta is a full box in ISO files; QuickTime's is not (its hdlr comes at once)
    let ilst_of = |meta: Bx| {
        let skip = if b.get(meta.data + 4..meta.data + 8) == Some(b"hdlr") { 0 } else { 4 };
        meta.children(b, skip).find(|x| &x.kind == b"ilst")
    };
    let ilst = udta.and_then(|u| u.child(b, b"meta")).and_then(ilst_of).or_else(|| moov.child(b, b"meta").and_then(ilst_of));
    if let Some(ilst) = ilst {
        for it in ilst.children(b, 0).take(ITEMS_MOST) {
            let (mut mean, mut name) = (String::new(), String::new());
            let mut data = None;
            for x in it.children(b, 0).take(64) {
                let text = || String::from_utf8_lossy(b.get(x.data + 4..x.end).unwrap_or(&[])).into_owned();
                match &x.kind {
                    b"mean" => mean = text(),
                    b"name" => name = text(),
                    b"data" if data.is_none() && x.data + 8 <= x.end => data = Some((u32at(b, x.data) & 0x00FF_FFFF, x.data + 8..x.end)),
                    _ => {}
                }
            }
            let name = if mean.is_empty() { name } else { format!("{mean}:{name}") };
            if let Some((kind, value)) = data {
                out.push(Item { key: it.kind, name, kind, value });
            }
        }
    }
    // QuickTime's user data text: ©xxx holding [u16 length][u16 language][text], one or more
    if let Some(u) = udta {
        for x in u.children(b, 0).take(ITEMS_MOST) {
            if x.kind[0] != 0xA9 || out.iter().any(|i| i.key == x.kind) || b.get(x.data + 4..x.data + 8) == Some(b"data") {
                continue;
            }
            let len = u16at(b, x.data) as usize;
            let s = x.data + 4;
            if x.data + 4 <= x.end && s + len <= x.end {
                out.push(Item { key: x.kind, name: String::new(), kind: 1, value: s..s + len });
            }
        }
    }
    out
}

/// A segment index's length (sidx, 8.16.3): the subsegments' durations added, in seconds.
pub fn sidx_seconds(b: &[u8], x: &Bx) -> f64 {
    let v1 = x.version(b) == 1;
    let scale = u32at(b, x.data + 8);
    let mut p = x.data + 12 + if v1 { 16 } else { 8 };
    let n = u16at(b, p + 2) as usize;
    p += 4;
    let n = n.min(x.end.saturating_sub(p) / 12);
    if scale == 0 {
        return 0.0;
    }
    let total: u64 = (0..n).map(|i| u32at(b, p + i * 12 + 4) as u64).sum();
    total as f64 / scale as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        [((data.len() + 8) as u32).to_be_bytes().to_vec(), kind.to_vec(), data.to_vec()].concat()
    }

    fn full(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        bx(kind, &[&[0u8, 0, 0, 0][..], data].concat())
    }

    fn be(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    /// A movie box alone (as a streaming reader holds it): one sound track of 100 000 one-byte
    /// samples (a fixed stsz) in two chunks, the second past 4 GiB (co64).
    fn moov_alone() -> Vec<u8> {
        let mvhd = full(b"mvhd", &[be(&[0, 0, 1000, 1000]), vec![0; 80]].concat());
        let tkhd = full(b"tkhd", &[be(&[0, 0, 1, 0, 1000]), vec![0; 60]].concat());
        let mdhd = full(b"mdhd", &[be(&[0, 0, 100_000, 100_000]), vec![0x15, 0xC7, 0, 0]].concat());
        let hdlr = full(b"hdlr", &[be(&[0]), b"soun".to_vec(), vec![0; 12], b"\0".to_vec()].concat());
        let stsd = full(b"stsd", &[be(&[1]), bx(b"sowt", &[0u8; 28])].concat());
        let stts = full(b"stts", &be(&[1, 100_000, 1]));
        let stsc = full(b"stsc", &be(&[1, 1, 50_000, 1]));
        let stsz = full(b"stsz", &be(&[1, 100_000]));
        let co64 = full(b"co64", &[be(&[2]), 1000u64.to_be_bytes().to_vec(), (5u64 << 30).to_be_bytes().to_vec()].concat());
        let stbl = bx(b"stbl", &[stsd, stts, stsc, stsz, co64].concat());
        let mdia = bx(b"mdia", &[mdhd, hdlr, bx(b"minf", &stbl)].concat());
        bx(b"moov", &[mvhd, bx(b"trak", &[tkhd, mdia].concat())].concat())
    }

    #[test]
    fn tables_of_a_movie_box_held_alone() {
        let b = moov_alone();
        let moov = top(&b, b"moov", 1).unwrap();
        let m = movie(&b, moov);
        let t = &m.tracks[0];
        // the whole-file reading counts no more samples than the bytes it was given
        assert_eq!(Index::of(&b, t, &m).count, b.len() as u64);
        // the tables alone, for a file of 6 GiB: every sample, at the file's offsets
        let ix = Index::of_tables(&b, t, 6 << 30);
        assert_eq!(ix.count, 100_000);
        let a = ix.at(&b, 0).unwrap();
        assert_eq!((a.offset, a.size), (1000, 1));
        let a = ix.at(&b, 50_001).unwrap();
        assert_eq!((a.offset, a.size), ((5u64 << 30) + 1, 1));
        assert!(a.bytes(&b).is_none(), "not in the movie box's bytes");
        // a file shorter than the tables say: no more samples than its bytes
        assert_eq!(Index::of_tables(&b, t, 30_000).count, 30_000);
    }
}
