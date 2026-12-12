//! The streaming reader of Phai's video player (ภ2): a film read straight from its file, a piece
//! at a time, so a film of 4-20 GB never has to be in memory, and what is held stays bounded
//! however long the film is. [`crate::open`] reads a whole file held in memory (the reference
//! the tests check this one against); [`Demuxer`] reads from anything `Read + Seek`.
//!
//! - **Matroska and WebM** (RFC 8794 EBML, RFC 9559 Matroska): the EBML header, the Segment
//!   (known or unknown size), SeekHead (followed, also to a second SeekHead and to Cues at the
//!   end), Info, Tracks (with Name, FlagDefault, FlagForced, DefaultDuration, CodecDelay,
//!   SeekPreRoll and ContentEncoding header stripping), Cues, Clusters (known or unknown size),
//!   SimpleBlock and BlockGroup (BlockDuration, ReferenceBlock), the three lacings, negative
//!   relative times. Everything else (Void, CRC-32, Tags, Attachments, Chapters, elements not
//!   known) is stepped over by its size, its body never read. Seeking goes by the Cues; without
//!   them, by a binary search over the file for clusters (their ID, then their Timestamp), never
//!   by reading the file through. Damage (a size bigger than its parent, bytes that are no
//!   element) is passed by looking for the next Cluster.
//! - **MP4 and MOV** (ISO/IEC 14496-12): the top-level boxes walked by their headers (mdat
//!   stepped over, 64-bit sizes, size 0 to the end); `moov` read into memory (at most
//!   [`MOOV_MOST`]) and its sample tables read by phai-audio's `mp4` on those bytes alone. Packets
//!   come in the file's order: one small cursor a track over the tables, the earliest in the file
//!   taken next. The edit list's start (empty edits, then the first edit's media time) moves
//!   the times. Fragments (moof/traf/tfhd/tfdt/trun) are read one moof at a time; seeking in
//!   them builds an index of the moofs as far as needed (each moof's place and first times).
//! - **IVF** (as `ivf.rs`): frame headers one after another; VP8 and VP9 key frames known by
//!   their first bytes.
//!
//! What it bears: offsets past 4 GiB (u64 everywhere); a file cut short anywhere (what is whole
//! is given, then the end, with no error; a file that is still growing is read further when
//! asked again); sizes that lie (nothing is allocated past the file's end, no frame over
//! [`FRAME_MOST`], which is skipped and said once as an error); loops (every walk moves forward
//! or is bounded); no panic on any input. What grows with the film is only what must: the Cues
//! (at most [`CUES_MOST`]), the fragment index and IVF's key frames (each at most a million).

use crate::mkv::vint;
use crate::{Error, Kind, Track};
use phai_audio::mp4 as iso;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Seek, SeekFrom};

/// The largest frame given (64 MiB); a larger one is skipped and said as an error.
pub const FRAME_MOST: u64 = 64 << 20;
/// The largest `moov` box read (256 MiB).
pub const MOOV_MOST: u64 = 256 << 20;
/// The most cue points held.
pub const CUES_MOST: usize = 1 << 21;
/// The largest Tracks, Cues or moof read into memory.
const HEAD_MOST: u64 = 64 << 20;
/// The largest SeekHead or Info read.
const SMALL_MOST: u64 = 1 << 20;
/// The most fragments indexed, and IVF key frames remembered.
const INDEX_MOST: usize = 1 << 20;
/// How far damage is passed over looking for the next cluster.
const RESYNC_MOST: u64 = 256 << 20;
/// The most samples of one moof.
const MOOF_SAMPLES_MOST: usize = 1 << 20;
/// Bytes read at once, and when only headers are wanted (scanning for a seek).
const BUF: usize = 64 << 10;
const BUF_SMALL: usize = 4 << 10;
const SEC: u128 = 1_000_000_000;

const READ_FAILED: Error = Error::Bad("the file could not be read");
const TOO_BIG: Error = Error::Bad("a frame over 64 MiB was left out");

/// One coded frame, with its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub track: u32,
    /// When it is shown, in nanoseconds.
    pub pts_ns: u64,
    /// How long it lasts, when the file says (BlockDuration or DefaultDuration; MP4's stts or
    /// trun).
    pub duration_ns: Option<u64>,
    /// Whether a decoder may start at it.
    pub keyframe: bool,
    /// Where its bytes are in the file (after a Matroska header stripping, the bytes put back
    /// are not there).
    pub offset: u64,
    pub data: Vec<u8>,
}

/// What a track says besides [`Track`]: what a player needs to choose and time it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackInfo {
    pub id: u32,
    /// Matroska's Name, MP4's handler name.
    pub name: String,
    /// FlagEnabled (MP4: tkhd's track_enabled).
    pub enabled: bool,
    /// FlagDefault: chosen when nothing else is asked (MP4: enabled).
    pub default: bool,
    /// FlagForced: subtitles shown even when subtitles are off.
    pub forced: bool,
    /// DefaultDuration: how long each frame lasts.
    pub default_duration_ns: Option<u64>,
    /// CodecDelay and SeekPreRoll (Opus: what the decoder must drop, and decode before a seek).
    pub codec_delay_ns: u64,
    pub seek_pre_roll_ns: u64,
    /// How much the MP4 edit list moved this track's times (already in the frames' times).
    pub edit_shift_ns: i64,
    /// Why this track's frames are not given (encrypted, compressed in a way not read yet).
    pub problem: Option<&'static str>,
    /// A video track's colour as the file says it (Matroska's Colour), for the picture.
    pub colour: Colour,
    /// The size to show a video track at (Matroska's DisplayWidth/Height in pixels, when the
    /// pixels are not square), else none.
    pub display: Option<(u32, u32)>,
}

/// A video track's colour as Matroska's Colour element says it (RFC 9559 5.1.4.1.28.x), its
/// codes those of ITU-T H.273; none where the file does not say (2, "unspecified", is none).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Colour {
    pub matrix: Option<u64>,
    /// 1: broadcast (limited), 2: full.
    pub range: Option<u64>,
    pub transfer: Option<u64>,
    pub primaries: Option<u64>,
    /// ChromaSitingHorz and Vert: 1 co-sited (left, top), 2 half.
    pub siting: Option<(u64, u64)>,
    /// The mastering display's brightest, in nits (MasteringMetadata's LuminanceMax), and the
    /// film's brightest pixel (MaxCLL).
    pub max_nits: Option<f64>,
    pub max_cll: Option<u64>,
}

impl Eq for Colour {}

// ---------------------------------------------------------------- the file, read in pieces

/// The file: read through a buffer of its own, so that many small reads are a few large ones;
/// its length taken at the start and asked again at the end (a file still being written).
struct Src<R> {
    r: R,
    len: u64,
    /// Where the reader is (None: not known after an error).
    pos: Option<u64>,
    buf: Vec<u8>,
    buf_at: u64,
    /// Reading headers only (a seek's scan): smaller pieces.
    small: bool,
}

impl<R: Read + Seek> Src<R> {
    fn new(mut r: R) -> Result<Src<R>, Error> {
        let len = r.seek(SeekFrom::End(0)).map_err(|_| READ_FAILED)?;
        Ok(Src { r, len, pos: Some(len), buf: Vec::new(), buf_at: 0, small: false })
    }

    /// Whether the file has grown since its length was taken.
    fn grew(&mut self) -> bool {
        self.pos = None;
        match self.r.seek(SeekFrom::End(0)) {
            Ok(n) => {
                self.pos = Some(n);
                if n > self.len {
                    self.len = n;
                    self.buf.clear();
                    return true;
                }
                false
            }
            Err(_) => false,
        }
    }

    fn raw(&mut self, at: u64, out: &mut [u8]) -> Result<usize, Error> {
        if self.pos != Some(at) {
            self.pos = None;
            self.r.seek(SeekFrom::Start(at)).map_err(|_| READ_FAILED)?;
        }
        self.pos = None;
        let mut n = 0;
        while n < out.len() {
            match self.r.read(&mut out[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Err(READ_FAILED),
            }
        }
        self.pos = Some(at + n as u64);
        Ok(n)
    }

    /// Up to `out.len()` bytes at `at` (fewer at the file's end): how many.
    fn read_at(&mut self, at: u64, out: &mut [u8]) -> Result<usize, Error> {
        let want = (out.len() as u64).min(self.len.saturating_sub(at)) as usize;
        if want == 0 {
            return Ok(0);
        }
        let out = &mut out[..want];
        let held = at >= self.buf_at && at - self.buf_at + want as u64 <= self.buf.len() as u64;
        if !held {
            if want >= BUF {
                return self.raw(at, out);
            }
            let n = ((if self.small { BUF_SMALL } else { BUF }).max(want) as u64).min(self.len - at) as usize;
            let mut buf = std::mem::take(&mut self.buf);
            buf.resize(n, 0);
            let got = self.raw(at, &mut buf)?;
            buf.truncate(got);
            self.buf = buf;
            self.buf_at = at;
        }
        let s = (at - self.buf_at) as usize;
        let n = want.min(self.buf.len().saturating_sub(s));
        out[..n].copy_from_slice(&self.buf[s..s + n]);
        Ok(n)
    }

    /// `n` bytes at `at`, when all of them are in the file (`n` is checked against the file
    /// before anything is allocated; callers keep it to their caps).
    fn bytes(&mut self, at: u64, n: u64) -> Result<Option<Vec<u8>>, Error> {
        if at.checked_add(n).is_none_or(|e| e > self.len) {
            return Ok(None);
        }
        let mut v = vec![0; n as usize];
        let got = self.read_at(at, &mut v)?;
        Ok((got == v.len()).then_some(v))
    }

    /// Whether `end` is inside the file (asking its length again when it is not).
    fn has(&mut self, end: u64) -> bool {
        end <= self.len || (self.grew() && end <= self.len)
    }
}

// ---------------------------------------------------------------- the demuxer

/// What reading the next frame came to.
enum Got {
    Frame(Frame),
    End,
    /// A frame not given, said once (it is passed; reading goes on).
    Skipped(Error),
}

enum Inner {
    Mkv(Box<Mkv>),
    Mp4(Box<Mp4>),
    Ivf(Box<Ivf>),
}

/// A film read from its file a piece at a time: its tracks, then its frames in the file's order
/// (as an [`Iterator`] of `Result<Frame, Error>`), and seeking.
pub struct Demuxer<R: Read + Seek> {
    src: Src<R>,
    format: String,
    duration_ns: u64,
    tracks: Vec<Track>,
    info: Vec<TrackInfo>,
    inner: Inner,
    pending: VecDeque<Frame>,
    damaged: u64,
    failed: bool,
}

impl<R: Read + Seek> Demuxer<R> {
    /// Opens a film: Matroska, WebM, MP4/MOV or IVF, known by its first bytes. Reads its header
    /// parts (and for Matroska without a Duration, the last cluster's times); no frame yet.
    pub fn open(r: R) -> Result<Demuxer<R>, Error> {
        let mut src = Src::new(r)?;
        let mut head = [0u8; 32];
        let n = src.read_at(0, &mut head)?;
        let head = &head[..n];
        let mut d = Demuxer { src, format: String::new(), duration_ns: 0, tracks: Vec::new(), info: Vec::new(), inner: Inner::Ivf(Box::default()), pending: VecDeque::new(), damaged: 0, failed: false };
        if crate::mkv::is_matroska(head) {
            let m = Mkv::open(&mut d.src, &mut d.format, &mut d.duration_ns, &mut d.tracks, &mut d.info, &mut d.damaged)?;
            d.inner = Inner::Mkv(Box::new(m));
        } else if iso::is_iso(head) {
            let m = Mp4::open(&mut d.src, &mut d.duration_ns, &mut d.tracks, &mut d.info)?;
            d.format = "MP4".into();
            d.inner = Inner::Mp4(Box::new(m));
        } else if crate::ivf::is_ivf(head) {
            let v = Ivf::open(&mut d.src, head, &mut d.duration_ns, &mut d.tracks, &mut d.info)?;
            d.format = "IVF".into();
            d.inner = Inner::Ivf(Box::new(v));
        } else {
            return Err(Error::Bad("not Matroska, WebM, MP4 or IVF"));
        }
        Ok(d)
    }

    /// "Matroska", "WebM", "MP4" or "IVF".
    pub fn format(&self) -> &str {
        &self.format
    }

    /// How long the film is, as its file says (Matroska without a Duration: the last cluster's
    /// last frame; IVF over 64 MiB: from its header's frame count).
    pub fn duration_ns(&self) -> u64 {
        self.duration_ns
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// The same tracks, in the same order, with what else they say.
    pub fn track_info(&self) -> &[TrackInfo] {
        &self.info
    }

    /// How many times damage was passed over (bytes that were no element, sizes that did not
    /// fit, cues that pointed at nothing).
    pub fn damaged(&self) -> u64 {
        self.damaged
    }

    /// Goes to the key frame of `track` at or before `ns` (the first key frame of the track
    /// when there is none before), and gives its time; the frames continue from there in the
    /// file's order (Matroska and IVF: from that frame's place; MP4: every track from its own
    /// sample at that time).
    pub fn seek(&mut self, ns: u64, track: u32) -> Result<u64, Error> {
        if !self.tracks.iter().any(|t| t.id == track) {
            return Err(Error::Bad("no such track"));
        }
        self.pending.clear();
        self.failed = false;
        let r = match &mut self.inner {
            Inner::Mkv(m) => m.seek(&mut self.src, ns, track, &mut self.damaged),
            Inner::Mp4(m) => m.seek(&mut self.src, ns, track, &mut self.damaged),
            Inner::Ivf(v) => v.seek(&mut self.src, ns),
        };
        let src = &mut self.src;
        if r.is_err() {
            src.small = false;
        }
        r
    }

    /// Gives back what it reads from.
    pub fn into_inner(self) -> R {
        self.src.r
    }
}

impl<R: Read + Seek> Iterator for Demuxer<R> {
    type Item = Result<Frame, Error>;

    /// The next frame in the file's order; `None` at the end (also of a file cut short). After
    /// the file could not be read, `None` until the next seek.
    fn next(&mut self) -> Option<Result<Frame, Error>> {
        if let Some(f) = self.pending.pop_front() {
            return Some(Ok(f));
        }
        if self.failed {
            return None;
        }
        let r = match &mut self.inner {
            Inner::Mkv(m) => m.next(&mut self.src, &mut self.pending, &mut self.damaged),
            Inner::Mp4(m) => m.next(&mut self.src, &mut self.damaged),
            Inner::Ivf(v) => v.next(&mut self.src),
        };
        match r {
            Ok(Got::Frame(f)) => Some(Ok(f)),
            Ok(Got::End) => None,
            Ok(Got::Skipped(e)) => Some(Err(e)),
            Err(e) => {
                self.failed = true;
                Some(Err(e))
            }
        }
    }
}

fn ns_of(units: u64, scale: u64) -> u64 {
    (units as u128 * SEC / scale.max(1) as u128).min(u64::MAX as u128) as u64
}

fn units_of(ns: u64, scale: u64) -> u64 {
    (ns as u128 * scale as u128 / SEC).min(u64::MAX as u128) as u64
}

// ---------------------------------------------------------------- Matroska

const EBML_ID: u64 = 0x1A45DFA3;
const DOCTYPE: u64 = 0x4282;
const SEGMENT: u64 = 0x18538067;
const SEEKHEAD: u64 = 0x114D9B74;
const SEEK: u64 = 0x4DBB;
const SEEK_ID: u64 = 0x53AB;
const SEEK_POSITION: u64 = 0x53AC;
const INFO: u64 = 0x1549A966;
const TIMESTAMP_SCALE: u64 = 0x2AD7B1;
const DURATION: u64 = 0x4489;
const TRACKS: u64 = 0x1654AE6B;
const TRACK_ENTRY: u64 = 0xAE;
const TRACK_NUMBER: u64 = 0xD7;
const TRACK_TYPE: u64 = 0x83;
const FLAG_ENABLED: u64 = 0xB9;
const FLAG_DEFAULT: u64 = 0x88;
const FLAG_FORCED: u64 = 0x55AA;
const DEFAULT_DURATION: u64 = 0x23E383;
const NAME: u64 = 0x536E;
const LANGUAGE: u64 = 0x22B59C;
const CODEC_ID: u64 = 0x86;
const CODEC_PRIVATE: u64 = 0x63A2;
const CODEC_DELAY: u64 = 0x56AA;
const SEEK_PRE_ROLL: u64 = 0x56BB;
const VIDEO: u64 = 0xE0;
const PIXEL_WIDTH: u64 = 0xB0;
const PIXEL_HEIGHT: u64 = 0xBA;
const DISPLAY_WIDTH: u64 = 0x54B0;
const DISPLAY_HEIGHT: u64 = 0x54BA;
const DISPLAY_UNIT: u64 = 0x54B2;
const COLOUR: u64 = 0x55B0;
const MATRIX_COEFFICIENTS: u64 = 0x55B1;
const CHROMA_SITING_HORZ: u64 = 0x55B7;
const CHROMA_SITING_VERT: u64 = 0x55B8;
const COLOUR_RANGE: u64 = 0x55B9;
const TRANSFER_CHARACTERISTICS: u64 = 0x55BA;
const PRIMARIES: u64 = 0x55BB;
const MAX_CLL: u64 = 0x55BC;
const MASTERING_METADATA: u64 = 0x55D0;
const LUMINANCE_MAX: u64 = 0x55D9;
const AUDIO: u64 = 0xE1;
const SAMPLING_FREQUENCY: u64 = 0xB5;
const CHANNELS: u64 = 0x9F;
const CONTENT_ENCODINGS: u64 = 0x6D80;
const CONTENT_ENCODING: u64 = 0x6240;
const CONTENT_ENCODING_SCOPE: u64 = 0x5032;
const CONTENT_ENCODING_TYPE: u64 = 0x5033;
const CONTENT_COMPRESSION: u64 = 0x5034;
const CONTENT_COMP_ALGO: u64 = 0x4254;
const CONTENT_COMP_SETTINGS: u64 = 0x4255;
const CONTENT_ENCRYPTION: u64 = 0x5035;
const CLUSTER: u64 = 0x1F43B675;
const TIMESTAMP: u64 = 0xE7;
const SIMPLE_BLOCK: u64 = 0xA3;
const BLOCK_GROUP: u64 = 0xA0;
const BLOCK: u64 = 0xA1;
const BLOCK_DURATION: u64 = 0x9B;
const REFERENCE_BLOCK: u64 = 0xFB;
const CUES: u64 = 0x1C53BB6B;
const CUE_POINT: u64 = 0xBB;
const CUE_TIME: u64 = 0xB3;
const CUE_TRACK_POSITIONS: u64 = 0xB7;
const CUE_TRACK: u64 = 0xF7;
const CUE_CLUSTER_POSITION: u64 = 0xF1;
const CLUSTER_ID: [u8; 4] = [0x1F, 0x43, 0xB6, 0x75];

/// The elements a cluster holds (RFC 9559 5.1.3; Void and CRC-32 anywhere, RFC 8794 11.3):
/// any other ends a cluster of unknown size.
fn in_cluster(id: u64) -> bool {
    matches!(id, TIMESTAMP | SIMPLE_BLOCK | BLOCK_GROUP | 0xA7 | 0xAB | 0xAF | 0x5854 | 0xEC | 0xBF)
}

/// The elements of the top level (RFC 9559 5.1) and the EBML header: never inside a cluster.
fn is_level1(id: u64) -> bool {
    matches!(id, CLUSTER | CUES | SEEKHEAD | INFO | TRACKS | EBML_ID | SEGMENT | 0x1254C367 | 0x1043A770 | 0x1941A469)
}

/// An element's header: its id, where its data begins, its size (None: unknown).
#[derive(Debug, Clone, Copy)]
struct Hdr {
    id: u64,
    data: u64,
    size: Option<u64>,
}

impl Hdr {
    fn end(&self) -> Option<u64> {
        self.size.and_then(|s| self.data.checked_add(s))
    }
}

enum H {
    El(Hdr),
    /// The bytes end before the header does.
    End,
    /// Bytes that are no element header.
    Bad,
}

/// The header at the start of `b` (which is at `at` in the file): an id of at most 4 bytes, a
/// size of at most 8 (RFC 8794 4, 5).
fn parse_hdr(b: &[u8], at: u64) -> H {
    let Some(&f) = b.first() else { return H::End };
    if f == 0 {
        return H::Bad;
    }
    let il = f.leading_zeros() as usize + 1;
    if il > 4 {
        return H::Bad;
    }
    let Some(&g) = b.get(il) else { return H::End };
    if g == 0 {
        return H::Bad;
    }
    let sl = g.leading_zeros() as usize + 1;
    if b.len() < il + sl {
        return H::End;
    }
    let id = b[..il].iter().fold(0u64, |v, &c| v << 8 | c as u64);
    let mut size = (g as u64) & (0xFFu64 >> sl);
    for &c in &b[il + 1..il + sl] {
        size = size << 8 | c as u64;
    }
    let unknown = size == (1u64 << (7 * sl)) - 1;
    H::El(Hdr { id, data: at + (il + sl) as u64, size: (!unknown).then_some(size) })
}

fn hdr<R: Read + Seek>(src: &mut Src<R>, at: u64) -> Result<H, Error> {
    let mut b = [0u8; 12];
    let n = src.read_at(at, &mut b)?;
    Ok(parse_hdr(&b[..n], at))
}

/// The children of `b[s..e]`, one after another: (id, data start, data end), each cut to `e`;
/// an unknown size runs to `e`.
struct Kids<'a> {
    b: &'a [u8],
    at: usize,
    end: usize,
}

fn kids(b: &[u8], s: usize, e: usize) -> Kids<'_> {
    Kids { b, at: s, end: e.min(b.len()) }
}

impl Iterator for Kids<'_> {
    type Item = (u64, usize, usize);

    fn next(&mut self) -> Option<(u64, usize, usize)> {
        if self.at >= self.end {
            return None;
        }
        let H::El(h) = parse_hdr(&self.b[self.at..self.end], self.at as u64) else {
            self.at = self.end;
            return None;
        };
        let data = h.data as usize;
        if data > self.end {
            self.at = self.end;
            return None;
        }
        let stop = match h.size {
            Some(s) => (data as u64).saturating_add(s).min(self.end as u64) as usize,
            None => self.end,
        };
        self.at = stop;
        Some((h.id, data, stop))
    }
}

/// Matroska's Colour element (its data `s..e`).
fn colour(b: &[u8], s: usize, e: usize) -> Colour {
    let mut c = Colour::default();
    let said = |v: u64| Some(v).filter(|&v| v != 2);
    let (mut h, mut v) = (0, 0);
    for (k, ks, ke) in kids(b, s, e) {
        match k {
            MATRIX_COEFFICIENTS => c.matrix = said(uint(b, ks, ke)),
            COLOUR_RANGE => c.range = Some(uint(b, ks, ke)).filter(|&r| r == 1 || r == 2),
            TRANSFER_CHARACTERISTICS => c.transfer = said(uint(b, ks, ke)),
            PRIMARIES => c.primaries = said(uint(b, ks, ke)),
            CHROMA_SITING_HORZ => h = uint(b, ks, ke),
            CHROMA_SITING_VERT => v = uint(b, ks, ke),
            MAX_CLL => c.max_cll = Some(uint(b, ks, ke)).filter(|&n| n > 0),
            MASTERING_METADATA => {
                for (m, ms, me) in kids(b, ks, ke) {
                    if m == LUMINANCE_MAX {
                        c.max_nits = Some(float(b, ms, me)).filter(|n| n.is_finite() && *n > 0.0 && *n < 1e6);
                    }
                }
            }
            _ => {}
        }
    }
    if h != 0 || v != 0 {
        c.siting = Some((h, v));
    }
    c
}

fn uint(b: &[u8], s: usize, e: usize) -> u64 {
    b.get(s..e).map(|x| x.iter().take(8).fold(0u64, |v, &c| v << 8 | c as u64)).unwrap_or(0)
}

fn float(b: &[u8], s: usize, e: usize) -> f64 {
    match b.get(s..e) {
        Some(x) if x.len() == 4 => f32::from_be_bytes([x[0], x[1], x[2], x[3]]) as f64,
        Some(x) if x.len() == 8 => f64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]),
        _ => 0.0,
    }
}

fn text(b: &[u8], s: usize, e: usize) -> String {
    b.get(s..e).map(|x| String::from_utf8_lossy(x).trim_end_matches('\0').to_string()).unwrap_or_default()
}

/// The frames of one block after its lacing (RFC 9559 10.3): (offset, length) of each in `b`.
/// (mkv.rs's, the same reading.)
fn laced(b: &[u8], start: usize, end: usize, flags: u8) -> Option<Vec<(usize, usize)>> {
    let lacing = (flags >> 1) & 3;
    if lacing == 0 {
        return Some(vec![(start, end.checked_sub(start)?)]);
    }
    let count = *b.get(start)? as usize + 1;
    let mut at = start + 1;
    let mut sizes: Vec<usize> = Vec::new();
    match lacing {
        1 => {
            // Xiph: each size as 255s and a last byte
            for _ in 0..count - 1 {
                let mut s = 0usize;
                loop {
                    let v = *b.get(at)? as usize;
                    at += 1;
                    s += v;
                    if v != 255 {
                        break;
                    }
                }
                sizes.push(s);
            }
        }
        3 => {
            // EBML: the first size, then signed differences
            let (first, l) = vint(b, at, true)?;
            at += l;
            sizes.push(usize::try_from(first).ok()?);
            for _ in 1..count - 1 {
                let (raw, l) = vint(b, at, true)?;
                at += l;
                let bias = (1i64 << (7 * l - 1)) - 1;
                let next = (*sizes.last()? as i64).checked_add(raw as i64)?.checked_sub(bias)?;
                sizes.push(usize::try_from(next).ok()?);
            }
        }
        _ => {}
    }
    let rest = end.checked_sub(at)?;
    if lacing == 2 {
        // fixed: all the same
        let each = rest / count;
        return Some((0..count).map(|i| (at + i * each, each)).collect());
    }
    let used = sizes.iter().try_fold(0usize, |a, &s| a.checked_add(s))?;
    sizes.push(rest.checked_sub(used)?);
    let mut out = Vec::with_capacity(sizes.len());
    for s in sizes {
        out.push((at, s));
        at += s;
    }
    (at <= end).then_some(out)
}

/// A track's reading: its header stripping, DefaultDuration, and why it is not read.
#[derive(Debug, Clone, Default)]
struct MkvTrack {
    id: u32,
    strip: Vec<u8>,
    default_duration: Option<u64>,
    problem: Option<&'static str>,
}

#[derive(Debug, Clone, Copy)]
struct Cue {
    time: u64,
    track: u32,
    pos: u64,
}

/// The cluster being read: where it starts and ends (None: unknown size), its Timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cl {
    start: u64,
    end: Option<u64>,
    base: u64,
}

/// A block found: the element's place, its cluster, the Block's bytes, whether a BlockGroup
/// said it is a key frame (no ReferenceBlock), its BlockDuration.
#[derive(Debug, Clone, Copy)]
struct Blk {
    pos: u64,
    cl: Cl,
    body: u64,
    end: u64,
    key: Option<bool>,
    duration: Option<u64>,
}

/// A block's header (RFC 9559 10.1): its track, time against its cluster, flags, the header's
/// length, and the frames laced in it.
#[derive(Debug, Clone, Copy)]
struct Head {
    track: u32,
    rel: i16,
    flags: u8,
    len: u64,
    count: u64,
}

/// Where a seek lands: a block (and the frames of its lacing to leave out), with its time.
#[derive(Debug, Clone, Copy)]
struct Found {
    cl: Cl,
    pos: u64,
    skip: usize,
    pts: u64,
}

struct Mkv {
    seg: u64,
    seg_end: Option<u64>,
    /// Nanoseconds a tick.
    scale: u64,
    first_cluster: Option<u64>,
    cues: Vec<Cue>,
    tracks: Vec<MkvTrack>,
    at: u64,
    cluster: Option<Cl>,
    /// Frames of the next block to leave out (a seek into a laced block).
    skip: usize,
    /// Where an element ran past the file's end, and the file's length then.
    stuck: Option<(u64, u64)>,
}

fn ticks(base: u64, rel: i16) -> u64 {
    if rel >= 0 {
        base.saturating_add(rel as u64)
    } else {
        base.saturating_sub(rel.unsigned_abs() as u64)
    }
}

impl Mkv {
    fn open<R: Read + Seek>(src: &mut Src<R>, format: &mut String, duration: &mut u64, tracks: &mut Vec<Track>, info: &mut Vec<TrackInfo>, damaged: &mut u64) -> Result<Mkv, Error> {
        // the EBML header: what kind of EBML this is
        let H::El(e) = hdr(src, 0)? else { return Err(Error::Bad("not Matroska")) };
        let size = e.size.ok_or(Error::Bad("an EBML header of unknown size"))?;
        if e.id != EBML_ID || size > 4096 {
            return Err(Error::Bad("not Matroska"));
        }
        let body = src.bytes(e.data, size)?.ok_or(Error::Bad("Matroska cut short in its header"))?;
        let doc = kids(&body, 0, body.len()).find(|k| k.0 == DOCTYPE).map(|k| text(&body, k.1, k.2)).unwrap_or_default();
        if doc != "matroska" && doc != "webm" {
            return Err(Error::Bad("an EBML file that is not Matroska or WebM"));
        }
        *format = if doc == "webm" { "WebM".into() } else { "Matroska".into() };
        // the segment, after the header (Void elements may come between)
        let mut at = e.data + size;
        let seg_h = loop {
            match hdr(src, at)? {
                H::El(h) if h.id == SEGMENT => break h,
                H::El(h) => match h.end() {
                    Some(end) if end > at && at - e.data < (1 << 20) => at = end,
                    _ => return Err(Error::Bad("Matroska without a segment")),
                },
                _ => return Err(Error::Bad("Matroska without a segment")),
            }
        };
        let mut m = Mkv { seg: seg_h.data, seg_end: seg_h.end(), scale: 1_000_000, first_cluster: None, cues: Vec::new(), tracks: Vec::new(), at: seg_h.data, cluster: None, skip: 0, stuck: None };
        let mut duration_ticks = 0.0f64;
        let mut seen: Vec<u64> = Vec::new();
        let mut seeks: Vec<(u64, u64)> = Vec::new();
        // the top level up to the first cluster
        let mut at = m.seg;
        let mut steps = 0;
        loop {
            steps += 1;
            if steps > 100_000 || m.seg_end.is_some_and(|e| at >= e) {
                break;
            }
            let H::El(h) = hdr(src, at)? else { break };
            if h.id == CLUSTER {
                m.first_cluster = Some(at);
                break;
            }
            if h.id == EBML_ID || h.id == SEGMENT {
                break;
            }
            m.level1(src, h, &mut seen, &mut seeks, &mut duration_ticks, tracks, info)?;
            match h.end() {
                Some(end) if end > at => at = end,
                _ => break,
            }
        }
        // what the SeekHeads point at and was not on the way (Cues at the end, mostly)
        let mut i = 0;
        while i < seeks.len() && i < 64 {
            let (id, p) = seeks[i];
            i += 1;
            if seen.contains(&id) && id != SEEKHEAD || !matches!(id, SEEKHEAD | INFO | TRACKS | CUES) {
                continue;
            }
            let pos = m.seg.saturating_add(p);
            if let H::El(h) = hdr(src, pos)? {
                if h.id == id {
                    m.level1(src, h, &mut seen, &mut seeks, &mut duration_ticks, tracks, info)?;
                    continue;
                }
            }
            *damaged += 1;
        }
        if m.first_cluster.is_none() {
            // stopped by damage or an element of unknown size: the next cluster after it
            m.first_cluster = find_cluster(src, at, RESYNC_MOST)?;
        }
        m.at = m.first_cluster.unwrap_or(at);
        *duration = (duration_ticks * m.scale as f64) as u64;
        if *duration == 0 {
            *duration = m.last_time(src, damaged)?;
            m.at = m.first_cluster.unwrap_or(at);
            m.cluster = None;
        }
        Ok(m)
    }

    /// A top-level element before the clusters: SeekHead, Info, Tracks and Cues are read, the
    /// rest left.
    #[allow(clippy::too_many_arguments)]
    fn level1<R: Read + Seek>(&mut self, src: &mut Src<R>, h: Hdr, seen: &mut Vec<u64>, seeks: &mut Vec<(u64, u64)>, duration_ticks: &mut f64, tracks: &mut Vec<Track>, info: &mut Vec<TrackInfo>) -> Result<(), Error> {
        let most = match h.id {
            SEEKHEAD | INFO => SMALL_MOST,
            TRACKS | CUES => HEAD_MOST,
            _ => return Ok(()),
        };
        if h.id != SEEKHEAD && seen.contains(&h.id) || seen.len() > 64 {
            return Ok(());
        }
        seen.push(h.id);
        let Some(size) = h.size else { return Ok(()) };
        if size > most {
            return Ok(());
        }
        // a part cut short is read as far as it goes
        let n = size.min(src.len.saturating_sub(h.data));
        let Some(b) = src.bytes(h.data, n)? else { return Ok(()) };
        match h.id {
            SEEKHEAD => {
                for (_, s, e) in kids(&b, 0, b.len()).filter(|k| k.0 == SEEK).take(1024) {
                    let (mut id, mut pos) = (0, None);
                    for (k, cs, ce) in kids(&b, s, e) {
                        match k {
                            SEEK_ID => id = uint(&b, cs, ce),
                            SEEK_POSITION => pos = Some(uint(&b, cs, ce)),
                            _ => {}
                        }
                    }
                    if let Some(p) = pos {
                        if seeks.len() < 4096 {
                            seeks.push((id, p));
                        }
                    }
                }
            }
            INFO => {
                for (k, s, e) in kids(&b, 0, b.len()) {
                    match k {
                        TIMESTAMP_SCALE => self.scale = uint(&b, s, e).max(1),
                        DURATION => *duration_ticks = float(&b, s, e),
                        _ => {}
                    }
                }
            }
            TRACKS => self.read_tracks(&b, tracks, info),
            CUES => self.read_cues(&b),
            _ => {}
        }
        Ok(())
    }

    fn read_tracks(&mut self, b: &[u8], tracks: &mut Vec<Track>, info: &mut Vec<TrackInfo>) {
        for (_, ts, te) in kids(b, 0, b.len()).filter(|k| k.0 == TRACK_ENTRY).take(4096) {
            let mut t = Track::default();
            let mut i = TrackInfo { enabled: true, default: true, ..TrackInfo::default() };
            let mut m = MkvTrack::default();
            let mut private_strip = Vec::new();
            for (k, s, e) in kids(b, ts, te) {
                match k {
                    TRACK_NUMBER => t.id = uint(b, s, e) as u32,
                    TRACK_TYPE => {
                        t.kind = match uint(b, s, e) {
                            1 => Kind::Video,
                            2 => Kind::Audio,
                            17 => Kind::Subtitle,
                            _ => Kind::Other,
                        }
                    }
                    CODEC_ID => t.codec = text(b, s, e),
                    CODEC_PRIVATE => t.private = b[s..e].to_vec(),
                    LANGUAGE => t.language = text(b, s, e),
                    NAME => i.name = text(b, s, e),
                    FLAG_ENABLED => i.enabled = uint(b, s, e) != 0,
                    FLAG_DEFAULT => i.default = uint(b, s, e) != 0,
                    FLAG_FORCED => i.forced = uint(b, s, e) != 0,
                    DEFAULT_DURATION => m.default_duration = Some(uint(b, s, e)).filter(|&d| d > 0),
                    CODEC_DELAY => i.codec_delay_ns = uint(b, s, e),
                    SEEK_PRE_ROLL => i.seek_pre_roll_ns = uint(b, s, e),
                    VIDEO => {
                        let (mut dw, mut dh, mut unit) = (0u64, 0u64, 0u64);
                        for (v, vs, ve) in kids(b, s, e) {
                            match v {
                                PIXEL_WIDTH => t.width = uint(b, vs, ve) as u32,
                                PIXEL_HEIGHT => t.height = uint(b, vs, ve) as u32,
                                DISPLAY_WIDTH => dw = uint(b, vs, ve),
                                DISPLAY_HEIGHT => dh = uint(b, vs, ve),
                                DISPLAY_UNIT => unit = uint(b, vs, ve),
                                COLOUR => i.colour = colour(b, vs, ve),
                                _ => {}
                            }
                        }
                        // in pixels, and not the picture's own size: the shape to show it in
                        if unit == 0 && dw > 0 && dh > 0 && dw <= 1 << 16 && dh <= 1 << 16 && (dw as u32, dh as u32) != (t.width, t.height) {
                            i.display = Some((dw as u32, dh as u32));
                        }
                    }
                    AUDIO => {
                        for (a, as_, ae) in kids(b, s, e) {
                            match a {
                                SAMPLING_FREQUENCY => t.rate = float(b, as_, ae) as u32,
                                CHANNELS => t.channels = uint(b, as_, ae) as u32,
                                _ => {}
                            }
                        }
                    }
                    CONTENT_ENCODINGS => {
                        let mut n = 0;
                        for (_, es, ee) in kids(b, s, e).filter(|k| k.0 == CONTENT_ENCODING) {
                            n += 1;
                            let (mut scope, mut kind, mut algo, mut settings, mut encrypted) = (1, 0, 0, Vec::new(), false);
                            for (c, cs, ce) in kids(b, es, ee) {
                                match c {
                                    CONTENT_ENCODING_SCOPE => scope = uint(b, cs, ce),
                                    CONTENT_ENCODING_TYPE => kind = uint(b, cs, ce),
                                    CONTENT_ENCRYPTION => encrypted = true,
                                    CONTENT_COMPRESSION => {
                                        for (z, zs, ze) in kids(b, cs, ce) {
                                            match z {
                                                CONTENT_COMP_ALGO => algo = uint(b, zs, ze),
                                                CONTENT_COMP_SETTINGS => settings = b[zs..ze].to_vec(),
                                                _ => {}
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            if kind != 0 || encrypted {
                                m.problem = Some("encrypted frames");
                            } else if algo == 3 {
                                // header stripping: these bytes were taken off every frame
                                if scope & 1 != 0 {
                                    m.strip = settings.clone();
                                }
                                if scope & 2 != 0 {
                                    private_strip = settings;
                                }
                            } else if algo == 0 {
                                m.problem = Some("zlib-compressed frames (not read yet)");
                            } else {
                                m.problem = Some("frames compressed by bzlib or LZO (not read)");
                            }
                        }
                        if n > 1 && m.problem.is_none() {
                            m.problem = Some("more than one content encoding (not read)");
                        }
                    }
                    _ => {}
                }
            }
            if !private_strip.is_empty() {
                t.private = [private_strip, std::mem::take(&mut t.private)].concat();
            }
            i.id = t.id;
            i.default_duration_ns = m.default_duration;
            i.problem = m.problem;
            m.id = t.id;
            if tracks.iter().any(|x| x.id == t.id) {
                continue;
            }
            tracks.push(t);
            info.push(i);
            self.tracks.push(m);
        }
    }

    fn read_cues(&mut self, b: &[u8]) {
        for (_, s, e) in kids(b, 0, b.len()).filter(|k| k.0 == CUE_POINT) {
            if self.cues.len() >= CUES_MOST {
                break;
            }
            let mut time = 0;
            let first = self.cues.len();
            for (k, cs, ce) in kids(b, s, e) {
                match k {
                    CUE_TIME => time = uint(b, cs, ce),
                    CUE_TRACK_POSITIONS if self.cues.len() < CUES_MOST && self.cues.len() - first < 64 => {
                        let (mut track, mut pos) = (0, None);
                        for (p, ps, pe) in kids(b, cs, ce) {
                            match p {
                                CUE_TRACK => track = uint(b, ps, pe) as u32,
                                CUE_CLUSTER_POSITION => pos = Some(uint(b, ps, pe)),
                                _ => {}
                            }
                        }
                        if let Some(p) = pos {
                            self.cues.push(Cue { time: 0, track, pos: self.seg.saturating_add(p) });
                        }
                    }
                    _ => {}
                }
            }
            for c in &mut self.cues[first..] {
                c.time = time;
            }
        }
        self.cues.sort_by_key(|c| c.time);
    }

    fn track(&self, id: u32) -> Option<&MkvTrack> {
        self.tracks.iter().find(|t| t.id == id)
    }

    /// Goes past damage: to the next cluster after `from`, or to the end.
    fn resync<R: Read + Seek>(&mut self, src: &mut Src<R>, from: u64, damaged: &mut u64) -> Result<(), Error> {
        *damaged += 1;
        self.cluster = None;
        self.at = find_cluster(src, from, RESYNC_MOST)?.unwrap_or(u64::MAX);
        Ok(())
    }

    /// The next block in the file (None: the end, or the end of what is there yet).
    fn step<R: Read + Seek>(&mut self, src: &mut Src<R>, damaged: &mut u64) -> Result<Option<Blk>, Error> {
        loop {
            if let Some(cl) = self.cluster {
                if cl.end.is_some_and(|e| self.at >= e) {
                    self.cluster = None;
                    continue;
                }
                let h = match hdr(src, self.at)? {
                    H::End => {
                        if src.grew() {
                            continue;
                        }
                        return Ok(None);
                    }
                    H::Bad => {
                        self.resync(src, self.at + 1, damaged)?;
                        continue;
                    }
                    H::El(h) => h,
                };
                if is_level1(h.id) || !in_cluster(h.id) && cl.end.is_none() {
                    // a cluster of unknown size ends at what it cannot hold; a top-level element
                    // inside a cluster of known size means that size was wrong
                    if cl.end.is_some() {
                        *damaged += 1;
                    }
                    self.cluster = None;
                    continue;
                }
                let Some(end) = h.end() else {
                    self.resync(src, self.at + 1, damaged)?;
                    continue;
                };
                if cl.end.is_some_and(|ce| end > ce) {
                    if cl.end.is_some_and(|ce| ce <= src.len) || src.has(end) {
                        // bigger than its cluster, which the file holds: damage
                        self.resync(src, self.at + 1, damaged)?;
                        continue;
                    }
                    // the file ends inside it: cut short
                    return Ok(None);
                }
                if !src.has(end) {
                    return Ok(None);
                }
                let pos = self.at;
                self.at = end;
                match h.id {
                    TIMESTAMP => {
                        let mut b = [0u8; 8];
                        let n = (end - h.data).min(8) as usize;
                        src.read_at(h.data, &mut b[..n])?;
                        if let Some(c) = &mut self.cluster {
                            c.base = uint(&b, 0, n);
                        }
                    }
                    SIMPLE_BLOCK => {
                        let cl = self.cluster.unwrap_or(cl);
                        return Ok(Some(Blk { pos, cl, body: h.data, end, key: None, duration: None }));
                    }
                    BLOCK_GROUP => {
                        let cl = self.cluster.unwrap_or(cl);
                        if let Some(b) = group(src, pos, cl, h.data, end)? {
                            return Ok(Some(b));
                        }
                    }
                    _ => {}
                }
            } else {
                let limit = self.seg_end.map_or(src.len, |e| e.min(src.len));
                if self.at >= limit {
                    if self.at != u64::MAX && self.seg_end.is_none_or(|e| self.at < e) && src.grew() {
                        continue;
                    }
                    return Ok(None);
                }
                let h = match hdr(src, self.at)? {
                    H::End => {
                        if src.grew() {
                            continue;
                        }
                        return Ok(None);
                    }
                    H::Bad => {
                        self.resync(src, self.at + 1, damaged)?;
                        continue;
                    }
                    H::El(h) => h,
                };
                match h.id {
                    CLUSTER => {
                        self.cluster = Some(Cl { start: self.at, end: h.end(), base: 0 });
                        self.at = h.data;
                    }
                    // a segment after this one (chained files): not read
                    EBML_ID | SEGMENT => return Ok(None),
                    _ => match h.end() {
                        Some(end) => {
                            if !src.has(end) {
                                // past the file's end: cut short there, or a size that lies with
                                // clusters after it (looked for once at each length)
                                if self.stuck != Some((self.at, src.len)) {
                                    self.stuck = Some((self.at, src.len));
                                    if let Some(p) = find_cluster(src, h.data, RESYNC_MOST)? {
                                        *damaged += 1;
                                        self.at = p;
                                        continue;
                                    }
                                }
                                return Ok(None);
                            }
                            self.at = end;
                        }
                        None => self.resync(src, h.data, damaged)?,
                    },
                }
            }
        }
    }

    /// The next frame (laced ones after the first are left in `pending`).
    fn next<R: Read + Seek>(&mut self, src: &mut Src<R>, pending: &mut VecDeque<Frame>, damaged: &mut u64) -> Result<Got, Error> {
        loop {
            let Some(blk) = self.step(src, damaged)? else { return Ok(Got::End) };
            if let Some(e) = self.frames(src, &blk, pending, damaged)? {
                return Ok(Got::Skipped(e));
            }
            if let Some(f) = pending.pop_front() {
                return Ok(Got::Frame(f));
            }
        }
    }

    /// A block's frames with their bytes, into `pending`; an error when one is too big.
    fn frames<R: Read + Seek>(&mut self, src: &mut Src<R>, blk: &Blk, pending: &mut VecDeque<Frame>, damaged: &mut u64) -> Result<Option<Error>, Error> {
        let skip = std::mem::take(&mut self.skip);
        let Some(h) = block_head(src, blk.body, blk.end)? else {
            *damaged += 1;
            return Ok(None);
        };
        let (strip, dd) = match self.track(h.track) {
            Some(t) if t.problem.is_some() => return Ok(None),
            Some(t) => (t.strip.clone(), t.default_duration),
            None => (Vec::new(), None),
        };
        let key = blk.key.unwrap_or(h.flags & 0x80 != 0);
        let pts = ticks(blk.cl.base, h.rel).saturating_mul(self.scale);
        let total = blk.end - blk.body;
        if total > FRAME_MOST {
            return Ok(Some(TOO_BIG));
        }
        let with = |data: &[u8]| if strip.is_empty() { data.to_vec() } else { [&strip[..], data].concat() };
        if (h.flags >> 1) & 3 == 0 {
            let at = blk.body + h.len;
            let Some(mut data) = src.bytes(at, blk.end - at)? else { return Ok(None) };
            if !strip.is_empty() {
                data = with(&data);
            }
            let duration = blk.duration.map(|d| d.saturating_mul(self.scale)).or(dd);
            pending.push_back(Frame { track: h.track, pts_ns: pts, duration_ns: duration, keyframe: key, offset: at, data });
            return Ok(None);
        }
        let Some(body) = src.bytes(blk.body, total)? else { return Ok(None) };
        let Some(parts) = laced(&body, h.len as usize, body.len(), h.flags) else {
            *damaged += 1;
            return Ok(None);
        };
        let one = parts.len() == 1;
        for (i, (s, n)) in parts.into_iter().enumerate().skip(skip) {
            let t = dd.map_or(pts, |d| pts.saturating_add(d.saturating_mul(i as u64)));
            let duration = if one { blk.duration.map(|d| d.saturating_mul(self.scale)).or(dd) } else { dd };
            pending.push_back(Frame { track: h.track, pts_ns: t, duration_ns: duration, keyframe: key, offset: blk.body + s as u64, data: with(&body[s..s + n]) });
        }
        Ok(None)
    }

    fn seek<R: Read + Seek>(&mut self, src: &mut Src<R>, ns: u64, track: u32, damaged: &mut u64) -> Result<u64, Error> {
        let first = self.first_cluster.ok_or(Error::Bad("no clusters to seek in"))?;
        let target = ns / self.scale;
        src.small = true;
        // the cues: of this track when it has any, else any track's (a cluster to start from)
        if !self.cues.is_empty() {
            let mine = self.cues.iter().any(|c| c.track == track);
            let at = self.cues.partition_point(|c| c.time <= target);
            let mut tried: Vec<u64> = Vec::new();
            for c in self.cues[..at].iter().rev().filter(|c| !mine || c.track == track) {
                if tried.len() >= 16 {
                    break;
                }
                if !tried.contains(&c.pos) {
                    tried.push(c.pos);
                }
            }
            for pos in tried {
                if !matches!(hdr(src, pos)?, H::El(h) if h.id == CLUSTER) {
                    *damaged += 1;
                    continue;
                }
                if let (Some(f), _) = self.scan(src, pos, ns, track, false, damaged)? {
                    return Ok(self.land(src, f));
                }
            }
        }
        // no cues (or none that led anywhere): clusters found by a binary search, further back
        // each time until a key frame is before the time
        let mut back = 0u64;
        for _ in 0..14 {
            let p = self.bsearch(src, first, target.saturating_sub(back))?;
            if let (Some(f), _) = self.scan(src, p, ns, track, false, damaged)? {
                return Ok(self.land(src, f));
            }
            if p <= first {
                break;
            }
            back = if back == 0 { (1_000_000_000 / self.scale).max(1) } else { back.saturating_mul(2) };
        }
        // nothing at or before: the track's first key frame
        match self.scan(src, first, ns, track, true, damaged)? {
            (_, Some(f)) => Ok(self.land(src, f)),
            _ => {
                src.small = false;
                self.at = first;
                self.cluster = None;
                Err(Error::Bad("no key frame of that track"))
            }
        }
    }

    fn land<R>(&mut self, src: &mut Src<R>, f: Found) -> u64 {
        src.small = false;
        self.cluster = Some(f.cl);
        self.at = f.pos;
        self.skip = f.skip;
        f.pts
    }

    /// Reads the blocks' headers from the cluster at `from`, through the clusters that begin at
    /// or before `ns` and one more: the latest key frame (the first in the file among equals) of `track` at or before `ns`, and the first seen (with
    /// `first_only`, that first one at once, how far ever it is).
    fn scan<R: Read + Seek>(&mut self, src: &mut Src<R>, from: u64, ns: u64, track: u32, first_only: bool, damaged: &mut u64) -> Result<(Option<Found>, Option<Found>), Error> {
        self.at = from;
        self.cluster = None;
        let target = ns / self.scale;
        let (mut best, mut first): (Option<Found>, Option<Found>) = (None, None);
        let mut start = None;
        // the first cluster after the time is read too (its blocks may be earlier: a negative
        // relative time), the one after it not
        let mut over = None;
        let dd = self.track(track).and_then(|t| t.default_duration);
        for _ in 0..(1 << 22) {
            let Some(blk) = self.step(src, damaged)? else { break };
            let s = *start.get_or_insert(blk.cl.start);
            if !first_only && blk.cl.start != s && blk.cl.base > target && *over.get_or_insert(blk.cl.start) != blk.cl.start {
                break;
            }
            let Some(h) = block_head(src, blk.body, blk.end)? else { continue };
            if h.track != track || !blk.key.unwrap_or(h.flags & 0x80 != 0) {
                continue;
            }
            let pts = ticks(blk.cl.base, h.rel).saturating_mul(self.scale);
            // a laced block's frame at or before the time
            let i = match dd {
                Some(d) if (h.flags >> 1) & 3 != 0 && ns > pts => ((ns - pts) / d).min(h.count - 1),
                _ => 0,
            };
            let f = Found { cl: blk.cl, pos: blk.pos, skip: i as usize, pts: pts.saturating_add(dd.unwrap_or(0).saturating_mul(i)) };
            if first.is_none() {
                first = Some(Found { skip: 0, pts, ..f });
                if first_only {
                    break;
                }
            }
            if f.pts <= ns && best.is_none_or(|b| f.pts > b.pts) {
                best = Some(f);
            }
        }
        Ok((best, first))
    }

    /// The last cluster found by a binary search over the file whose Timestamp is at or before
    /// `target` (the first cluster when none is).
    fn bsearch<R: Read + Seek>(&mut self, src: &mut Src<R>, first: u64, target: u64) -> Result<u64, Error> {
        let (mut lo, mut hi) = (first, src.len);
        for _ in 0..64 {
            if hi.saturating_sub(lo) <= 1 << 18 {
                break;
            }
            let mid = lo + (hi - lo) / 2;
            match find_cluster(src, mid, (hi - mid).min(RESYNC_MOST / 2))? {
                Some(p) if p < hi => match cluster_time(src, p)? {
                    Some(t) if t <= target => lo = p,
                    _ => hi = mid,
                },
                _ => hi = mid,
            }
        }
        Ok(lo)
    }

    /// The time of the last frame (for a file without a Duration): the latest frame among the
    /// clusters in the file's last megabytes.
    fn last_time<R: Read + Seek>(&mut self, src: &mut Src<R>, damaged: &mut u64) -> Result<u64, Error> {
        let Some(first) = self.first_cluster else { return Ok(0) };
        src.small = true;
        let mut most = 0;
        for back in [1u64 << 20, 4 << 20, 16 << 20, 64 << 20] {
            let from = src.len.saturating_sub(back).max(first);
            let Some(p) = find_cluster(src, from, src.len - from)? else {
                if from == first {
                    break;
                }
                continue;
            };
            self.at = p;
            self.cluster = None;
            for _ in 0..(1 << 22) {
                let Some(blk) = self.step(src, damaged)? else { break };
                if let Some(h) = block_head(src, blk.body, blk.end)? {
                    most = most.max(ticks(blk.cl.base, h.rel).saturating_mul(self.scale));
                }
            }
            break;
        }
        src.small = false;
        Ok(most)
    }
}

/// A BlockGroup's Block, BlockDuration and ReferenceBlock, read by their headers.
fn group<R: Read + Seek>(src: &mut Src<R>, pos: u64, cl: Cl, data: u64, end: u64) -> Result<Option<Blk>, Error> {
    let mut at = data;
    let mut b = Blk { pos, cl, body: 0, end: 0, key: Some(true), duration: None };
    let mut found = false;
    for _ in 0..64 {
        if at >= end {
            break;
        }
        let H::El(h) = hdr(src, at)? else { break };
        let Some(e) = h.end().filter(|&e| e <= end) else { break };
        match h.id {
            BLOCK if !found => {
                (b.body, b.end, found) = (h.data, e, true);
            }
            BLOCK_DURATION => {
                let mut x = [0u8; 8];
                let n = (e - h.data).min(8) as usize;
                src.read_at(h.data, &mut x[..n])?;
                b.duration = Some(uint(&x, 0, n));
            }
            // a block that refers to another is no key frame (RFC 9559 10.2)
            REFERENCE_BLOCK => b.key = Some(false),
            _ => {}
        }
        at = e;
    }
    Ok(found.then_some(b))
}

/// A block's header at `at` (its data ending at `end`).
fn block_head<R: Read + Seek>(src: &mut Src<R>, at: u64, end: u64) -> Result<Option<Head>, Error> {
    let mut b = [0u8; 12];
    let want = (end.saturating_sub(at)).min(12) as usize;
    let n = src.read_at(at, &mut b[..want])?;
    let b = &b[..n];
    let Some((track, l)) = vint(b, 0, true) else { return Ok(None) };
    if b.len() < l + 3 || track > u32::MAX as u64 {
        return Ok(None);
    }
    let flags = b[l + 2];
    let count = if (flags >> 1) & 3 != 0 { b.get(l + 3).map_or(1, |&c| c as u64 + 1) } else { 1 };
    Ok(Some(Head { track: track as u32, rel: i16::from_be_bytes([b[l], b[l + 1]]), flags, len: (l + 3) as u64, count }))
}

/// Whether a cluster begins at `p`: its ID and size, then an element a cluster holds (or the
/// end of the file).
fn is_cluster<R: Read + Seek>(src: &mut Src<R>, p: u64) -> Result<bool, Error> {
    let H::El(h) = hdr(src, p)? else { return Ok(false) };
    if h.id != CLUSTER {
        return Ok(false);
    }
    Ok(match hdr(src, h.data)? {
        H::El(k) => in_cluster(k.id) && (k.size.is_some() || k.id == BLOCK_GROUP),
        H::End => true,
        H::Bad => false,
    })
}

/// The first cluster at or after `from`, looking at most `most` bytes on.
fn find_cluster<R: Read + Seek>(src: &mut Src<R>, from: u64, most: u64) -> Result<Option<u64>, Error> {
    let end = from.saturating_add(most).min(src.len);
    let mut at = from;
    let mut win = vec![0u8; BUF];
    while at < end {
        let want = ((end - at).saturating_add(3) as usize).min(BUF);
        let got = src.read_at(at, &mut win[..want])?;
        if got < 4 {
            break;
        }
        for i in 0..got - 3 {
            if at + i as u64 >= end {
                break;
            }
            if win[i] == CLUSTER_ID[0] && win[i..i + 4] == CLUSTER_ID && is_cluster(src, at + i as u64)? {
                return Ok(Some(at + i as u64));
            }
        }
        at += (got - 3) as u64;
    }
    Ok(None)
}

/// A cluster's Timestamp (before its first block).
fn cluster_time<R: Read + Seek>(src: &mut Src<R>, p: u64) -> Result<Option<u64>, Error> {
    let H::El(c) = hdr(src, p)? else { return Ok(None) };
    let mut at = c.data;
    for _ in 0..16 {
        let H::El(h) = hdr(src, at)? else { return Ok(None) };
        let Some(e) = h.end() else { return Ok(None) };
        match h.id {
            TIMESTAMP => {
                let mut b = [0u8; 8];
                let n = (e - h.data).min(8) as usize;
                let got = src.read_at(h.data, &mut b[..n])?;
                return Ok((got == n).then(|| uint(&b, 0, n)));
            }
            SIMPLE_BLOCK | BLOCK_GROUP => return Ok(None),
            _ => at = e,
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------- MP4

/// A box's header in the file: its type and where it ends (size 0: the file's end; may be past
/// the end of a file cut short).
#[derive(Debug, Clone, Copy)]
struct IsoBox {
    kind: [u8; 4],
    end: u64,
}

fn box_head<R: Read + Seek>(src: &mut Src<R>, at: u64) -> Result<Option<IsoBox>, Error> {
    let mut b = [0u8; 16];
    let n = src.read_at(at, &mut b)?;
    if n < 8 {
        return Ok(None);
    }
    let kind = [b[4], b[5], b[6], b[7]];
    let (size, head) = match u32::from_be_bytes([b[0], b[1], b[2], b[3]]) {
        0 => (src.len.saturating_sub(at), 8),
        1 if n == 16 => (u64::from_be_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]), 16),
        1 => return Ok(None),
        s => (s as u64, 8),
    };
    if size < head {
        return Ok(None);
    }
    Ok(Some(IsoBox { kind, end: at.saturating_add(size) }))
}

/// A run-length table (stts, ctts: entries of a count and a value), followed sample by sample.
#[derive(Debug, Clone, Copy, Default)]
struct Run {
    at: usize,
    n: usize,
    i: usize,
    left: u64,
}

impl Run {
    fn of(b: &[u8], x: Option<iso::Bx>) -> Run {
        let Some(x) = x else { return Run::default() };
        let n = (iso::u32at(b, x.data + 4) as usize).min(x.end.saturating_sub(x.data + 8) / 8);
        let mut r = Run { at: x.data + 8, n, i: 0, left: 0 };
        r.load(b);
        r
    }

    fn load(&mut self, b: &[u8]) {
        while self.i < self.n {
            self.left = iso::u32at(b, self.at + self.i * 8) as u64;
            if self.left > 0 {
                return;
            }
            self.i += 1;
        }
        self.left = 0;
    }

    /// The value of the sample here (0 past the table), not moving on.
    fn peek(&self, b: &[u8]) -> u32 {
        if self.i < self.n {
            iso::u32at(b, self.at + self.i * 8 + 4)
        } else {
            0
        }
    }

    fn take(&mut self, b: &[u8]) -> u32 {
        if self.i >= self.n {
            return 0;
        }
        let v = self.peek(b);
        self.left -= 1;
        if self.left == 0 {
            self.i += 1;
            self.load(b);
        }
        v
    }

    /// Goes to sample `k`: the values before it added.
    fn go(&mut self, b: &[u8], mut k: u64) -> u64 {
        self.i = 0;
        self.load(b);
        let mut sum = 0u64;
        while self.i < self.n && k > 0 {
            let v = self.peek(b) as u64;
            let c = self.left.min(k);
            sum = sum.saturating_add(c.saturating_mul(v));
            k -= c;
            self.left -= c;
            if self.left == 0 {
                self.i += 1;
                self.load(b);
            }
        }
        sum
    }

    /// The last sample whose start (the values before it added) is at or before `t`.
    fn find(&self, b: &[u8], t: u64) -> u64 {
        let (mut k, mut acc) = (0u64, 0u64);
        for i in 0..self.n {
            let c = iso::u32at(b, self.at + i * 8) as u64;
            let d = iso::u32at(b, self.at + i * 8 + 4) as u64;
            if c == 0 {
                continue;
            }
            let span = c.saturating_mul(d);
            if d > 0 && t < acc.saturating_add(span) {
                return k + (t - acc) / d;
            }
            acc = acc.saturating_add(span);
            k = k.saturating_add(c);
        }
        k.saturating_sub(1)
    }
}

/// A track of an MP4: its sample tables, followed by a cursor.
struct Mp4Track {
    id: u32,
    scale: u64,
    /// The edit list's start, in the track's units (added to every time).
    shift: i64,
    ix: iso::Index,
    count: u64,
    cur: Option<iso::At>,
    stts: Run,
    ctts: Run,
    stss: Option<(usize, usize)>,
    sync_i: usize,
    dts: u64,
    defaults: iso::Defaults,
    /// The time the tables end at (where fragments carry on).
    tables_end: u64,
    /// The next fragment's time when it has no tfdt.
    frag_dts: u64,
}

impl Mp4Track {
    fn is_sync(&mut self, b: &[u8], k: u64) -> bool {
        let Some((at, n)) = self.stss else { return true };
        let no = k + 1;
        while self.sync_i < n && (iso::u32at(b, at + self.sync_i * 4) as u64) < no {
            self.sync_i += 1;
        }
        self.sync_i < n && iso::u32at(b, at + self.sync_i * 4) as u64 == no
    }

    /// The sync sample at or before `k` (the first one when none is).
    fn sync_before(&self, b: &[u8], k: u64) -> u64 {
        let Some((at, n)) = self.stss else { return k };
        if n == 0 {
            return 0;
        }
        let (mut lo, mut hi) = (0usize, n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if (iso::u32at(b, at + mid * 4) as u64) <= k + 1 {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let i = lo.saturating_sub(1);
        (iso::u32at(b, at + i * 4) as u64).saturating_sub(1).min(self.count.saturating_sub(1))
    }

    fn pts_ns(&self, dts: u64, cto: i64) -> u64 {
        let pts = (dts as i64).saturating_add(cto).max(0).saturating_add(self.shift).max(0);
        ns_of(pts as u64, self.scale)
    }

    /// Puts the cursor at sample `k`: its time.
    fn go(&mut self, b: &[u8], k: u64) -> u64 {
        self.cur = if k < self.count { self.ix.at(b, k) } else { None };
        self.dts = self.stts.go(b, k);
        self.ctts.go(b, k);
        self.sync_i = 0;
        if let Some((at, n)) = self.stss {
            let (mut lo, mut hi) = (0usize, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if (iso::u32at(b, at + mid * 4) as u64) < k + 1 {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            self.sync_i = lo;
        }
        self.pts_ns(self.dts, self.ctts.peek(b) as i32 as i64)
    }

    /// The track's time in its units for `ns` (the edit list's start taken off).
    fn units(&self, ns: u64) -> u64 {
        (units_of(ns, self.scale) as i64).saturating_sub(self.shift).max(0) as u64
    }
}

/// A sample of a fragment.
#[derive(Debug, Clone, Copy)]
struct Smp {
    track: u32,
    offset: u64,
    size: u32,
    dts: u64,
    cto: i64,
    dur: u32,
    key: bool,
    /// Its place in its moof (the fragments' order).
    n: u32,
}

/// A moof in the index: where it is and the first time of each track in it.
struct FragAt {
    pos: u64,
    end: u64,
    starts: Vec<(u32, u64)>,
}

struct Mp4 {
    moov: Vec<u8>,
    tr: Vec<Mp4Track>,
    frag: bool,
    moov_end: u64,
    /// The next top-level box to look at for a moof.
    top: u64,
    queue: VecDeque<Smp>,
    frags: Vec<FragAt>,
    indexed: u64,
    index_dts: Vec<(u32, u64)>,
}

impl Mp4 {
    fn open<R: Read + Seek>(src: &mut Src<R>, duration: &mut u64, tracks: &mut Vec<Track>, info: &mut Vec<TrackInfo>) -> Result<Mp4, Error> {
        // the top-level boxes by their headers, to the moov
        let mut at = 0u64;
        let mut moov = None;
        for _ in 0..(1 << 20) {
            let Some(x) = box_head(src, at)? else { break };
            if &x.kind == b"moov" {
                moov = Some((at, x));
                break;
            }
            if x.end <= at || x.end >= src.len {
                break;
            }
            at = x.end;
        }
        let (moov_at, x) = moov.ok_or(Error::Bad("MP4 without a moov box (or cut short before it)"))?;
        if x.end - moov_at > MOOV_MOST {
            return Err(Error::Bad("a moov box over 256 MiB"));
        }
        let b = src.bytes(moov_at, x.end - moov_at)?.ok_or(Error::Bad("MP4 cut short in its moov box"))?;
        let mb = iso::boxes(&b, 0, b.len()).next().ok_or(Error::Bad("a damaged moov box"))?;
        let m = iso::movie(&b, mb);
        if m.timescale > 0 {
            *duration = ns_of(if m.duration > 0 { m.duration } else { m.fragment_duration }, m.timescale as u64);
        }
        let mut tr = Vec::new();
        for t in &m.tracks {
            let Some(stbl) = t.stbl else { continue };
            let mut track = Track { id: t.id, language: t.language.clone(), ..Track::default() };
            track.kind = match &t.handler {
                b"vide" => Kind::Video,
                b"soun" => Kind::Audio,
                b"sbtl" | b"text" | b"subt" => Kind::Subtitle,
                _ => Kind::Other,
            };
            // the sample entry: the codec, and the size or the sample rate (as mp4.rs)
            if let Some(e) = t.entry {
                track.codec = String::from_utf8_lossy(&e.kind).into_owned();
                match track.kind {
                    Kind::Video => {
                        track.width = iso::u16at(&b, e.data + 24) as u32;
                        track.height = iso::u16at(&b, e.data + 26) as u32;
                        if let Some(x) = iso::boxes(&b, e.data + 78, e.end).find(|x| matches!(&x.kind, b"avcC" | b"hvcC" | b"av1C" | b"vpcC")) {
                            track.private = b[x.data..x.end].to_vec();
                        }
                    }
                    Kind::Audio => {
                        let s = iso::sound(&b, &e);
                        track.channels = s.channels;
                        track.rate = s.rate;
                        let found = iso::boxes(&b, s.boxes_at, e.end).find_map(|x| match &x.kind {
                            b"esds" | b"dOps" | b"dfLa" => Some(x),
                            b"wave" => x.child(&b, b"esds"),
                            _ => None,
                        });
                        if let Some(x) = found {
                            track.private = b[x.data..x.end].to_vec();
                        }
                    }
                    _ => {}
                }
            }
            let scale = t.timescale.max(1) as u64;
            // the edit list's start: empty edits first, then where the media begins
            let mut shift = 0i64;
            let mut empty = 0u64;
            for e in &t.edits {
                if e.media_time == -1 {
                    empty = empty.saturating_add(e.duration);
                    continue;
                }
                if e.media_time >= 0 && e.rate == 0x10000 {
                    let lead = (empty as u128 * scale as u128 / m.timescale.max(1) as u128).min(i64::MAX as u128) as i64;
                    shift = lead.saturating_sub(e.media_time);
                }
                break;
            }
            let ix = iso::Index::of_tables(&b, t, src.len);
            let stts = Run::of(&b, stbl.child(&b, b"stts"));
            let ctts = Run::of(&b, stbl.child(&b, b"ctts"));
            let stss = stbl.child(&b, b"stss").map(|x| (x.data + 8, (iso::u32at(&b, x.data + 4) as usize).min(x.end.saturating_sub(x.data + 8) / 4)));
            let count = ix.count;
            let tables_end = iso::stts_total(&b, &stbl).1;
            let name = iso::path(&b, &t.trak, &[b"mdia", b"hdlr"])
                .and_then(|h| b.get(h.data + 24..h.end))
                .map(|n| {
                    // QuickTime's name is a counted string, ISO's ends with a NUL
                    let n = if n.first().is_some_and(|&c| c as usize + 1 == n.len()) { &n[1..] } else { n };
                    String::from_utf8_lossy(n).trim_end_matches('\0').trim().to_string()
                })
                .unwrap_or_default();
            info.push(TrackInfo { id: t.id, name, enabled: t.enabled, default: t.enabled, edit_shift_ns: if shift >= 0 { ns_of(shift as u64, scale) as i64 } else { -(ns_of(shift.unsigned_abs(), scale) as i64) }, ..TrackInfo::default() });
            tracks.push(track);
            let mut c = Mp4Track { id: t.id, scale, shift, cur: None, ix, count, stts, ctts, stss, sync_i: 0, dts: 0, defaults: t.defaults, tables_end, frag_dts: tables_end };
            c.cur = if count > 0 { c.ix.at(&b, 0) } else { None };
            tr.push(c);
        }
        let index_dts = tr.iter().map(|t| (t.id, t.tables_end)).collect();
        let moov_end = x.end;
        Ok(Mp4 { moov: b, tr, frag: m.fragmented, moov_end, top: moov_end, queue: VecDeque::new(), frags: Vec::new(), indexed: moov_end, index_dts })
    }

    fn next<R: Read + Seek>(&mut self, src: &mut Src<R>, damaged: &mut u64) -> Result<Got, Error> {
        loop {
            // the tables: the sample earliest in the file among the tracks
            let mut best: Option<(usize, u64)> = None;
            for (i, t) in self.tr.iter().enumerate() {
                if let Some(a) = t.cur {
                    if best.is_none_or(|(_, o)| a.offset < o) {
                        best = Some((i, a.offset));
                    }
                }
            }
            if let Some((i, _)) = best {
                let b = &self.moov;
                let t = &mut self.tr[i];
                let Some(a) = t.cur else { continue };
                let size = a.size as u64;
                let end = a.offset.saturating_add(size);
                if size <= FRAME_MOST && !src.has(end) {
                    // cut short here (the earliest sample: every other is after it); asked
                    // again, a file still being written goes on
                    return Ok(Got::End);
                }
                let delta = t.stts.take(b);
                let cto = t.ctts.take(b) as i32 as i64;
                let key = t.is_sync(b, a.k);
                let dts = t.dts;
                t.dts = dts.saturating_add(delta as u64);
                t.cur = if a.k + 1 < t.count { t.ix.after(b, a) } else { None };
                if size > FRAME_MOST {
                    return Ok(Got::Skipped(TOO_BIG));
                }
                let Some(data) = src.bytes(a.offset, size)? else { return Ok(Got::End) };
                return Ok(Got::Frame(Frame { track: t.id, pts_ns: t.pts_ns(dts, cto), duration_ns: Some(ns_of(delta as u64, t.scale)), keyframe: key, offset: a.offset, data }));
            }
            // the fragments, a moof at a time
            if let Some(s) = self.queue.front().copied() {
                let size = s.size as u64;
                if size > FRAME_MOST {
                    self.queue.pop_front();
                    return Ok(Got::Skipped(TOO_BIG));
                }
                let Some(data) = src.bytes(s.offset, size)? else {
                    if src.grew() {
                        continue;
                    }
                    return Ok(Got::End);
                };
                self.queue.pop_front();
                let Some(t) = self.tr.iter().find(|t| t.id == s.track) else { continue };
                return Ok(Got::Frame(Frame { track: s.track, pts_ns: t.pts_ns(s.dts, s.cto), duration_ns: Some(ns_of(s.dur as u64, t.scale)), keyframe: s.key, offset: s.offset, data }));
            }
            if !self.frag {
                return Ok(Got::End);
            }
            let Some(x) = box_head(src, self.top)? else {
                if src.grew() {
                    continue;
                }
                return Ok(Got::End);
            };
            if x.end <= self.top {
                *damaged += 1;
                return Ok(Got::End);
            }
            if &x.kind == b"moof" {
                if !src.has(x.end) {
                    return Ok(Got::End);
                }
                match self.read_moof(src, self.top, x.end)? {
                    Some((samples, ends)) => {
                        for (id, d) in ends {
                            if let Some(t) = self.tr.iter_mut().find(|t| t.id == id) {
                                t.frag_dts = d;
                            }
                        }
                        self.queue.extend(samples);
                    }
                    None => *damaged += 1,
                }
            }
            self.top = x.end;
        }
    }

    /// A moof's samples in the file's order, and each track's time after it.
    #[allow(clippy::type_complexity)]
    fn read_moof<R: Read + Seek>(&self, src: &mut Src<R>, pos: u64, end: u64) -> Result<Option<(Vec<Smp>, Vec<(u32, u64)>)>, Error> {
        if end - pos > HEAD_MOST {
            return Ok(None);
        }
        let Some(b) = src.bytes(pos, end - pos)? else { return Ok(None) };
        let starts: Vec<(u32, u64)> = self.tr.iter().map(|t| (t.id, t.frag_dts)).collect();
        Ok(Some(parse_moof(&b, pos, &self.tr, &starts)))
    }

    fn seek<R: Read + Seek>(&mut self, src: &mut Src<R>, ns: u64, track: u32, damaged: &mut u64) -> Result<u64, Error> {
        let ti = self.tr.iter().position(|t| t.id == track).ok_or(Error::Bad("no such track"))?;
        self.queue.clear();
        let in_tables = self.tr[ti].count > 0 && (!self.frag || self.tr[ti].units(ns) < self.tr[ti].tables_end);
        if in_tables {
            let b = &self.moov;
            let t = &mut self.tr[ti];
            let u = t.units(ns);
            let k = t.stts.find(b, u).min(t.count - 1);
            let mut s = t.sync_before(b, k);
            let mut pts = t.go(b, s);
            if pts > ns && s > 0 {
                // a key frame shown later than it is decoded: the one before
                let s2 = t.sync_before(b, s - 1);
                if s2 < s {
                    s = s2;
                    pts = t.go(b, s);
                }
            }
            let _ = s;
            // the other tracks from their own sample at that time
            for (j, o) in self.tr.iter_mut().enumerate() {
                if j == ti {
                    continue;
                }
                let u = o.units(pts);
                if o.count == 0 || u >= o.tables_end && o.tables_end > 0 {
                    // nothing of it at that time: it has ended
                    o.cur = None;
                    continue;
                }
                let k = o.stts.find(b, u).min(o.count - 1);
                let s = o.sync_before(b, k);
                o.go(b, s);
            }
            for t in &mut self.tr {
                t.frag_dts = t.tables_end;
            }
            self.top = self.moov_end;
            return Ok(pts);
        }
        if !self.frag {
            return Err(Error::Bad("no samples in that track"));
        }
        self.seek_frags(src, ns, ti, damaged)
    }

    /// Seeking in the fragments: the moofs indexed as far as the time, the last with a key
    /// frame of the track at or before it.
    fn seek_frags<R: Read + Seek>(&mut self, src: &mut Src<R>, ns: u64, ti: usize, damaged: &mut u64) -> Result<u64, Error> {
        let id = self.tr[ti].id;
        let u = self.tr[ti].units(ns);
        src.small = true;
        // index the moofs up to one that starts the track after the time
        while self.frags.len() < INDEX_MOST {
            if self.frags.last().is_some_and(|f| f.starts.iter().any(|&(t, d)| t == id && d > u)) {
                break;
            }
            let Some(x) = box_head(src, self.indexed)? else { break };
            if x.end <= self.indexed {
                *damaged += 1;
                break;
            }
            if &x.kind == b"moof" {
                if !src.has(x.end) || x.end - self.indexed > HEAD_MOST {
                    break;
                }
                let Some(b) = src.bytes(self.indexed, x.end - self.indexed)? else { break };
                let (samples, ends) = parse_moof(&b, self.indexed, &self.tr, &self.index_dts);
                let mut starts: Vec<(u32, u64)> = Vec::new();
                for s in &samples {
                    if !starts.iter().any(|x| x.0 == s.track) {
                        starts.push((s.track, s.dts));
                    }
                }
                // the first sample of each track in the order of the runs, not of the file
                for st in &mut starts {
                    if let Some(m) = samples.iter().filter(|s| s.track == st.0).min_by_key(|s| s.n) {
                        st.1 = m.dts;
                    }
                }
                for (t, d) in ends {
                    match self.index_dts.iter_mut().find(|x| x.0 == t) {
                        Some(x) => x.1 = d,
                        None => self.index_dts.push((t, d)),
                    }
                }
                self.frags.push(FragAt { pos: self.indexed, end: x.end, starts });
            }
            self.indexed = x.end;
        }
        let with: Vec<usize> = (0..self.frags.len()).filter(|&i| self.frags[i].starts.iter().any(|x| x.0 == id)).collect();
        let at = with.partition_point(|&i| self.frags[i].starts.iter().any(|&(t, d)| t == id && d <= u));
        // the latest moof starting at or before the time, then those before it; else the first
        let order: Vec<(usize, bool)> = with[..at].iter().rev().take(64).map(|&i| (i, false)).chain(with[at..].iter().take(1).map(|&i| (i, true))).collect();
        for (fi, later) in order {
            let f = &self.frags[fi];
            let (pos, end) = (f.pos, f.end);
            let starts = f.starts.clone();
            let Some(b) = src.bytes(pos, end - pos)? else { continue };
            let (samples, ends) = parse_moof(&b, pos, &self.tr, &starts);
            let keys = samples.iter().filter(|s| s.track == id && s.key);
            let key = if later { keys.min_by_key(|s| s.n) } else { keys.filter(|s| s.dts <= u).max_by_key(|s| s.n) };
            let Some(key) = key.copied() else { continue };
            let key_ns = self.tr[ti].pts_ns(key.dts, key.cto);
            let tr = &self.tr;
            let keep = |s: &Smp| {
                if s.track == id {
                    return s.n >= key.n;
                }
                // the other tracks from their sample at that time on
                tr.iter().find(|t| t.id == s.track).is_some_and(|t| t.pts_ns(s.dts.saturating_add(s.dur as u64), s.cto) > key_ns)
            };
            self.queue = samples.into_iter().filter(keep).collect();
            for t in &mut self.tr {
                t.cur = None;
                if let Some(&(_, d)) = ends.iter().find(|x| x.0 == t.id) {
                    t.frag_dts = d;
                }
            }
            self.top = end;
            src.small = false;
            return Ok(key_ns);
        }
        src.small = false;
        Err(Error::Bad("no key frame of that track"))
    }
}

/// A moof's track fragments (14496-12 8.8): every sample of a track known here, with its place,
/// size, times and whether it is a sync sample, in the file's order; and each track's time after
/// it. `b` is the moof box (at `pos` in the file); `starts` the time each track carries on from
/// when a fragment has no tfdt. (The places as phai-audio's `Index::fragments` finds them.)
fn parse_moof(b: &[u8], pos: u64, tracks: &[Mp4Track], starts: &[(u32, u64)]) -> (Vec<Smp>, Vec<(u32, u64)>) {
    let mut out: Vec<Smp> = Vec::new();
    let mut ends: Vec<(u32, u64)> = Vec::new();
    let Some(moof) = iso::boxes(b, 0, b.len()).next() else { return (out, ends) };
    // the first track fragment's data starts at the moof by default; each after at the end of
    // the one before's data
    let mut base_next = pos;
    for traf in moof.children(b, 0).filter(|x| &x.kind == b"traf") {
        let Some(tfhd) = traf.child(b, b"tfhd") else { continue };
        let fl = tfhd.flags(b);
        let mut p = tfhd.data + 8;
        let id = iso::u32at(b, tfhd.data + 4);
        let track = tracks.iter().find(|t| t.id == id);
        let mut d = track.map(|t| t.defaults).unwrap_or_default();
        let base = if fl & 0x1 != 0 {
            p += 8;
            iso::u64at(b, p - 8)
        } else if fl & 0x20000 != 0 {
            pos
        } else {
            base_next
        };
        for (bit, field) in [(0x2, &mut d.description), (0x8, &mut d.duration), (0x10, &mut d.size), (0x20, &mut d.flags)] {
            if fl & bit != 0 {
                *field = iso::u32at(b, p);
                p += 4;
            }
        }
        if p > tfhd.end {
            continue;
        }
        let mut dts = match traf.child(b, b"tfdt") {
            Some(x) if x.version(b) == 1 => iso::u64at(b, x.data + 4),
            Some(x) => iso::u32at(b, x.data + 4) as u64,
            None => ends.iter().chain(starts.iter()).find(|x| x.0 == id).map_or(0, |x| x.1),
        };
        let mut at = base;
        for trun in traf.children(b, 0).filter(|x| &x.kind == b"trun") {
            let fl = trun.flags(b);
            let mut q = trun.data + 8;
            let claimed = iso::u32at(b, trun.data + 4) as u64;
            if fl & 0x1 != 0 {
                at = base.saturating_add_signed(iso::u32at(b, q) as i32 as i64);
                q += 4;
            }
            let first_flags = if fl & 0x4 != 0 {
                q += 4;
                Some(iso::u32at(b, q - 4))
            } else {
                None
            };
            const FIELDS: [u32; 4] = [0x100, 0x200, 0x400, 0x800];
            let stride = 4 * FIELDS.iter().filter(|&&f| fl & f != 0).count();
            let field_at = |f: u32| q + 4 * FIELDS.iter().take_while(|&&g| g != f).filter(|&&g| fl & g != 0).count();
            let room = if stride > 0 { trun.end.saturating_sub(q) as u64 / stride as u64 } else { u64::MAX };
            if q > trun.end {
                continue;
            }
            if track.is_none() {
                // another track's run: only where its data ends matters (its sizes added; a
                // table of them is at most the box's bytes)
                let n = claimed.min(room);
                if fl & 0x200 != 0 {
                    for i in 0..n as usize {
                        at = at.saturating_add(iso::u32at(b, field_at(0x200) + i * stride) as u64);
                    }
                } else {
                    at = at.saturating_add(n.saturating_mul(d.size as u64));
                }
                continue;
            }
            let count = claimed.min(room).min(MOOF_SAMPLES_MOST.saturating_sub(out.len()) as u64);
            for i in 0..count as usize {
                let get = |f: u32| iso::u32at(b, field_at(f) + i * stride);
                let dur = if fl & 0x100 != 0 { get(0x100) } else { d.duration };
                let size = if fl & 0x200 != 0 { get(0x200) } else { d.size };
                let flags = if fl & 0x400 != 0 {
                    get(0x400)
                } else if i == 0 && first_flags.is_some() {
                    first_flags.unwrap_or(0)
                } else {
                    d.flags
                };
                // version 0 says unsigned, but writers put negative offsets there too
                let cto = if fl & 0x800 != 0 { get(0x800) as i32 as i64 } else { 0 };
                out.push(Smp { track: id, offset: at, size, dts, cto, dur, key: flags & 0x0001_0000 == 0, n: out.len() as u32 });
                at = at.saturating_add(size as u64);
                dts = dts.saturating_add(dur as u64);
            }
        }
        match ends.iter_mut().find(|x| x.0 == id) {
            Some(x) => x.1 = dts,
            None => ends.push((id, dts)),
        }
        base_next = at;
    }
    out.sort_by_key(|s| s.offset);
    (out, ends)
}

// ---------------------------------------------------------------- IVF

#[derive(Default)]
struct Ivf {
    start: u64,
    at: u64,
    rate: u32,
    scale: u32,
    /// 8 or 9 for VP8 and VP9 (their key frames are known), 0 for the rest.
    vp: u8,
    /// Key frames seen: place and time.
    keys: Vec<(u64, u64)>,
    /// How far the key frames are known.
    indexed: u64,
}

/// Whether a VP8 or VP9 frame is a key frame, by its first bytes (VP8: RFC 6386 9.1; VP9:
/// the uncompressed header's frame_type, spec 6.2).
fn vp_key(vp: u8, d: &[u8]) -> bool {
    match (vp, d.first()) {
        (8, Some(&c)) => c & 1 == 0,
        (9, Some(&c)) => {
            if c >> 6 != 2 {
                return false;
            }
            let profile = ((c >> 5) & 1) | (((c >> 4) & 1) << 1);
            let mut bit = 4;
            if profile == 3 {
                bit += 1;
            }
            // show_existing_frame, then frame_type (0: a key frame)
            if (c >> (7 - bit)) & 1 == 1 {
                return false;
            }
            bit += 1;
            if bit > 7 {
                return d.get(1).is_some_and(|&n| n >> 7 == 0);
            }
            (c >> (7 - bit)) & 1 == 0
        }
        _ => false,
    }
}

impl Ivf {
    fn open<R: Read + Seek>(src: &mut Src<R>, head: &[u8], duration: &mut u64, tracks: &mut Vec<Track>, info: &mut Vec<TrackInfo>) -> Result<Ivf, Error> {
        let le16 = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]) as u32;
        let le32 = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let start = (le16(6) as u64).max(32);
        let fourcc = &head[8..12];
        let (codec, vp) = match fourcc {
            b"VP90" => ("V_VP9".to_string(), 9),
            b"VP80" => ("V_VP8".to_string(), 8),
            b"AV01" => ("V_AV1".to_string(), 0),
            other => (String::from_utf8_lossy(other).into_owned(), 0),
        };
        tracks.push(Track { id: 1, kind: Kind::Video, codec, width: le16(12), height: le16(14), ..Track::default() });
        info.push(TrackInfo { id: 1, enabled: true, default: true, ..TrackInfo::default() });
        let mut v = Ivf { start, at: start, rate: le32(16), scale: le32(20), vp, keys: Vec::new(), indexed: start };
        if src.len <= 64 << 20 {
            // a small file: every frame's header (the length, and the key frames on the way)
            src.small = true;
            *duration = v.index(src, u64::MAX)?;
            src.small = false;
        } else {
            let frames = le32(24) as u64;
            *duration = v.time(frames.saturating_sub(1));
        }
        Ok(v)
    }

    fn time(&self, pts: u64) -> u64 {
        if self.rate != 0 {
            (pts as u128 * self.scale as u128 * SEC / self.rate as u128).min(u64::MAX as u128) as u64
        } else {
            pts.saturating_mul(1000)
        }
    }

    /// Reads frame headers from where the key frames are known, until a frame later than `ns`:
    /// the latest time seen.
    fn index<R: Read + Seek>(&mut self, src: &mut Src<R>, ns: u64) -> Result<u64, Error> {
        let mut most = 0;
        loop {
            let mut h = [0u8; 13];
            let n = src.read_at(self.indexed, &mut h)?;
            if n < 12 {
                break;
            }
            let size = u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as u64;
            let pts = self.time(u64::from_le_bytes([h[4], h[5], h[6], h[7], h[8], h[9], h[10], h[11]]));
            let end = self.indexed + 12 + size;
            if end > src.len {
                break;
            }
            let mut d = [0u8; 2];
            let k = src.read_at(self.indexed + 12, &mut d[..size.min(2) as usize])?;
            if (self.vp_key(&d[..k]) || self.indexed == self.start) && self.keys.len() < INDEX_MOST {
                self.keys.push((self.indexed, pts));
            }
            most = most.max(pts);
            self.indexed = end;
            if pts > ns {
                break;
            }
        }
        Ok(most)
    }

    fn vp_key(&self, d: &[u8]) -> bool {
        vp_key(self.vp, d)
    }

    fn next<R: Read + Seek>(&mut self, src: &mut Src<R>) -> Result<Got, Error> {
        let mut h = [0u8; 12];
        if src.read_at(self.at, &mut h)? < 12 && !(src.grew() && src.read_at(self.at, &mut h)? == 12) {
            return Ok(Got::End);
        }
        let size = u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let pts = self.time(u64::from_le_bytes([h[4], h[5], h[6], h[7], h[8], h[9], h[10], h[11]]));
        let at = self.at;
        let end = at + 12 + size;
        if !src.has(end) {
            return Ok(Got::End);
        }
        self.at = end;
        if size > FRAME_MOST {
            return Ok(Got::Skipped(TOO_BIG));
        }
        let Some(data) = src.bytes(at + 12, size)? else { return Ok(Got::End) };
        let keyframe = self.vp_key(&data) || at == self.start;
        if at >= self.indexed {
            if keyframe && self.keys.len() < INDEX_MOST {
                self.keys.push((at, pts));
            }
            self.indexed = end;
        }
        Ok(Got::Frame(Frame { track: 1, pts_ns: pts, duration_ns: None, keyframe, offset: at + 12, data }))
    }

    fn seek<R: Read + Seek>(&mut self, src: &mut Src<R>, ns: u64) -> Result<u64, Error> {
        src.small = true;
        if self.keys.last().is_none_or(|k| k.1 <= ns) {
            self.index(src, ns)?;
        }
        src.small = false;
        let i = self.keys.partition_point(|k| k.1 <= ns);
        let (at, pts) = if i > 0 { self.keys[i - 1] } else { self.keys.first().copied().unwrap_or((self.start, 0)) };
        self.at = at;
        Ok(pts)
    }
}

#[cfg(test)]
impl<R: Read + Seek> Demuxer<R> {
    /// The bytes the reader holds (its buffer, the frames waiting, its tables and indexes).
    fn held(&self) -> usize {
        let inner = match &self.inner {
            Inner::Mkv(m) => m.cues.capacity() * std::mem::size_of::<Cue>() + m.tracks.iter().map(|t| std::mem::size_of::<MkvTrack>() + t.strip.capacity()).sum::<usize>(),
            Inner::Mp4(m) => m.moov.capacity() + m.queue.capacity() * std::mem::size_of::<Smp>() + m.tr.capacity() * std::mem::size_of::<Mp4Track>() + m.frags.iter().map(|f| std::mem::size_of::<FragAt>() + f.starts.capacity() * 16).sum::<usize>(),
            Inner::Ivf(v) => v.keys.capacity() * 16,
        };
        self.src.buf.capacity() + self.pending.iter().map(|f| f.data.capacity()).sum::<usize>() + inner + self.tracks.iter().map(|t| t.private.capacity() + t.codec.capacity()).sum::<usize>()
    }
}

#[cfg(test)]
#[path = "demux_tests.rs"]
mod tests;
