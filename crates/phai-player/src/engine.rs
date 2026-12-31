//! The engine: a film played by three threads beside the window, so the window never waits for
//! the disk or a decoder, and the sound never waits for the window.
//!
//! - **The reader** owns the file ([`phai_video::demux::Demuxer`], a piece at a time: a film of
//!   20 GB is never in memory). It hands the picture's packets to the picture thread and the
//!   sound's to the sound thread through channels that hold a few each, so it never runs far
//!   ahead and memory stays the same however long the film; subtitle packets become cues kept
//!   for the window. It answers the window's orders (jump, other sound or subtitle track, stop).
//! - **The picture thread** decodes (VP9 today: phai-video's own; AV1 and H.264 to come) and turns
//!   each frame into the screen's pixels at the size the window last asked
//!   ([`phai_video::picture`], on threads), and keeps at most [`FRAMES`] of them ready.
//! - **The sound thread** decodes (phai-audio's [`phai_audio::codec`]), makes it stereo, as loud as
//!   asked and at the device's rate (phai-sound), and writes it to PipeWire or the card, which
//!   waits as the device plays. What it has written less what the device has not played yet is
//!   **the clock**: the picture follows the sound, as people hear a late picture less than late lips.
//!   With no sound (none in the film, none it can play, no device), the clock is the wall's.
//! - **The window** ([`Engine::tick`], many times a second) takes the frame whose time has come,
//!   throws away those it is too late for, and shows the subtitle cues of the moment.
//!
//! Every jump has a new generation number: packets and frames of an older one still on their way
//! are thrown away, so a jump is seen and heard at once. Pause stops the clock, corks the device
//! and leaves the threads waiting on full channels.
//!
//! What it bears: a film cut short (plays what is there, then ends), a damaged packet (that
//! frame lost, the next key frame starts again), a codec not read yet (the other track plays and
//! the window says which), no sound device (the picture plays on the wall's clock), a jump while
//! a jump is under way, a window resized while playing (the next frames come at the new size),
//! closing at any moment (the threads end when their channels close).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use phai_sound::{mix, Sink};
use phai_video::demux::{Demuxer, Frame as Packet};
use phai_video::subtitle::{self, Cue};
use phai_video::{Kind, Track};

/// Frames decoded and ready at most.
pub const FRAMES: usize = 4;
/// Packets waiting for the picture and for the sound.
/// Deep enough that a slow moment of the picture does not stop the sound (the file is read in its
/// own order, the picture's packets beside the sound's): about four seconds of either; packets are
/// small (a 4K film's are some hundred KB), so this is a few MB at most.
const VIDEO_DEPTH: usize = 128;
const AUDIO_DEPTH: usize = 256;
/// The clock is moved to the sound's only when they differ by more than this: the device's
/// delay is read in steps, and a clock moved on every step goes back and forth.
const DRIFT: u64 = 80_000_000;
/// A frame later than this is not shown (the next one is).
const LATE: u64 = 40_000_000;
/// The picture this far behind goes on at the film's next key frame: the packets it has not taken stand before the
/// sound's in the file, and at four seconds or so (`VIDEO_DEPTH`) the sound would stop too.
const FAR_BEHIND: u64 = 2_000_000_000;
/// The sound waits this long at most for the first picture after a jump.
const WAIT_AT_MOST: Duration = Duration::from_millis(2500);
/// Where a key frame after a jump's time is looked for.
const LOOK_ON: u64 = 10_000_000_000;
/// Cues kept from the film's own subtitle tracks at most (a film has a few thousand).
const MOST_CUES: usize = 50_000;

/// What opens a sound sink at a rate for a film (output::open with the settings; none in tests).
pub type Opener = Box<dyn FnMut(u32, &str) -> Result<Box<dyn Sink>, String> + Send>;

/// The film's clock: where it is (ns), from when, running or not, how fast.
#[derive(Debug, Clone, Copy)]
struct Clock {
    base: u64,
    at: Instant,
    running: bool,
    speed: f64,
}

impl Clock {
    fn now(&self) -> u64 {
        if !self.running {
            return self.base;
        }
        self.base + (self.at.elapsed().as_nanos() as f64 * self.speed) as u64
    }
    fn set(&mut self, ns: u64) {
        self.base = ns;
        self.at = Instant::now();
    }
}

impl Info {
    /// The video track's shape to show it in: its display size when the file gives one (pixels
    /// not square), else its pictures' size.
    pub fn film_size(&self) -> Option<(u32, u32)> {
        let i = self.tracks.iter().position(|t| Some(t.id) == self.video)?;
        let t = &self.tracks[i];
        let shape = self.track_info.get(i).and_then(|ti| ti.display).unwrap_or((t.width, t.height));
        (shape.0 > 0 && shape.1 > 0).then_some(shape)
    }
}

/// A frame ready to show: its time and its pixels (R G B A) at the size it was made for; or, `raw`, as NV12 at its own size, for the
/// desktop to size and colour.
#[derive(Clone)]
pub struct Shown {
    pub gen: u64,
    pub pts: u64,
    pub w: usize,
    pub h: usize,
    pub px: Arc<[u8]>,
    pub raw: bool,
    /// Another for each frame made, whatever the film.
    pub number: u64,
}

impl Shown {
    /// A raw one made into pixels of `w` x `h`: the desktop no longer takes it (a menu opened over it).
    pub fn drawn(&mut self, w: usize, h: usize) {
        if self.raw {
            let mut px = vec![0; w * h * 4];
            phai_video::picture::draw_nv12_rgba(&self.px, (self.w, self.h), &mut px, w, h, 2);
            (self.px, self.w, self.h, self.raw) = (px.into(), w, h, false);
        }
    }
}

static MADE: AtomicU64 = AtomicU64::new(0);

/// What the threads share with the window.
struct Shared {
    gen: AtomicU64,
    paused: AtomicBool,
    clock: Mutex<Clock>,
    /// Jumped, and no picture of the new place yet: the clock and the sound wait for it (`Shared::settle`).
    waiting: Mutex<Option<Instant>>,
    /// The sound thread keeps the clock (it has a device and a track that plays).
    sound_clock: AtomicBool,
    frames: Mutex<std::collections::VecDeque<Shown>>,
    /// The size (device pixels) frames are made at; (0, 0): their own.
    target: Mutex<(usize, usize)>,
    /// Frames as the decoder makes them, where the film is of the kind the desktop takes.
    raw: AtomicBool,
    /// The volume as it is heard (mix::loud), as f32 bits.
    volume: AtomicU32,
    cues: Mutex<Vec<Cue>>,
    /// What the reader and decoders have to say: why a track cannot play, the end.
    notes: Mutex<Vec<Note>>,
    /// The reader has given all; the picture thread has decoded all it was given.
    read_all: AtomicBool,
    video_done: AtomicBool,
    /// The time the picture needs for a second of film, in seconds, as f32 bits (`Run`; [`PACE`] until it is known).
    pace: AtomicU32,
    /// Frames dropped as too late (for the file's info).
    dropped: AtomicU64,
    stop: AtomicBool,
}

impl Shared {
    /// After a jump the film goes on when its first picture is there, or none is to come, or it has kept the sound
    /// waiting long enough ([`WAIT_AT_MOST`]). True while it still waits. The clock used to run from the jump on, so
    /// the picture started as late as its decoder needed to come there from the key frame before.
    fn settle(&self) -> bool {
        let mut w = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        let Some(since) = *w else { return false };
        let gen = self.gen.load(Ordering::SeqCst);
        let there = self.video_done.load(Ordering::Relaxed) || self.frames.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|f| f.gen == gen);
        if !there && since.elapsed() < WAIT_AT_MOST {
            return true;
        }
        *w = None;
        let mut c = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        let now = c.now();
        c.set(now);
        c.running = !self.paused.load(Ordering::Relaxed);
        false
    }
}

/// What the engine tells the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    /// The picture cannot be shown: why, in Thai (a codec not read yet).
    NoPicture(String),
    /// The sound cannot be heard: why, in Thai.
    NoSound(String),
    /// The file could not be read further: why.
    Damaged(String),
}

/// What the window asks the reader.
enum Order {
    Seek(u64, Land),
    Audio(Option<u32>),
    Subs(Option<u32>),
}

/// Where a jump may land.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Land {
    /// At the very time, or at the key frame before it when this machine would take too long to come there.
    There,
    /// At the key frame at or before it: seen at once, whatever the decoder's speed (the slider: a film of two hours
    /// has some seconds to each of its pixels anyway).
    Key,
    /// Some seconds on or back from here (ns): at the very time when that is soon done, else at the key frame nearest it
    /// on that side of here.
    From(u64),
}

/// How long the way from the key frame before it to a jump's time may take, before it lands on a key frame instead.
const SOON: f64 = 0.6e9;
/// Half the film's time, until it is measured.
const PACE: f32 = 0.5;
/// A jump on or back moves the film this much at least.
const A_STEP: u64 = 1_000_000_000;

/// Where a jump to `ns` lands: `before`, the key frame at or before it; `after`, one later (asked for only when it is
/// needed; the same as `before` when there is none); `pace`, the time a decoder needs for a nanosecond of film.
fn landing(ns: u64, how: Land, before: u64, after: impl FnOnce() -> u64, pace: f64) -> u64 {
    if before >= ns {
        return ns;
    }
    let takes = (ns - before) as f64 * pace;
    match how {
        Land::Key => before,
        Land::There if takes > WAIT_AT_MOST.as_nanos() as f64 => before,
        Land::From(here) if takes > SOON => {
            let right = |k: u64| if ns < here { k + A_STEP <= here } else { k >= here + A_STEP };
            // a key frame every ten seconds is common: the one before may be where the film is already, or twice as far back
            let far = [before, after()].into_iter().filter(|&k| right(k)).min_by_key(|k| k.abs_diff(ns));
            far.unwrap_or(ns)
        }
        Land::There | Land::From(_) => ns,
    }
}

/// A packet on its way, of a generation; None: the reader is at the end.
enum Item {
    Packet(u64, Packet),
    /// Jumped: forget what came before (the decoder starts again at the next key frame);
    /// frames before the time are not shown.
    Flush(u64, u64),
    End(u64),
    /// The sound track changed (sent before the Flush that follows it).
    Track(Box<Track>),
}

/// What a film is.
#[derive(Debug, Clone, Default)]
pub struct Info {
    pub path: PathBuf,
    pub format: String,
    pub duration_ns: u64,
    pub tracks: Vec<Track>,
    /// What each track says besides (in the order of `tracks`): names, colour, display shape.
    pub track_info: Vec<phai_video::demux::TrackInfo>,
    pub video: Option<u32>,
    pub audio: Option<u32>,
    pub subs: Option<u32>,
}

/// A film playing.
pub struct Engine {
    shared: Arc<Shared>,
    orders: Sender<Order>,
    pub info: Info,
    /// The frame shown now.
    pub shown: Option<Shown>,
    ended: bool,
    traced: Option<Instant>,
    /// When the last jump was asked for, until its picture is shown (told with PHAI_PLAYER_TRACE).
    jumped: Option<Instant>,
}

/// The tracks people choose among, of `kind`.
pub fn tracks_of(info: &Info, kind: Kind) -> Vec<&Track> {
    info.tracks.iter().filter(|t| t.kind == kind).collect()
}

/// Whether the picture codec `codec` is read here: VP9 and AV1, both Phai's own (phai-video).
pub fn picture_codec_read(codec: &str) -> bool {
    matches!(codec, "V_VP9" | "vp09" | "VP90") || is_av1(codec) || is_h264(codec)
}

/// Whether the film's picture is one shown here.
fn has_picture(tracks: &[Track], video: Option<u32>) -> bool {
    tracks.iter().any(|t| Some(t.id) == video && picture_codec_read(&t.codec))
}

/// H.264 as Matroska and MP4 name it.
fn is_h264(codec: &str) -> bool {
    matches!(codec, "V_MPEG4/ISO/AVC" | "avc1" | "avc3")
}

/// AV1 as Matroska/WebM, MP4 and IVF name it.
fn is_av1(codec: &str) -> bool {
    matches!(codec, "V_AV1" | "av01" | "AV01")
}

/// The picture's decoder for a track's codec: VP9, AV1 or H.264.
enum Pictures {
    Vp9(phai_video::vp9::Decoder),
    Av1(phai_video::av1::Decoder),
    H264(phai_video::h264::Decoder),
}

impl Pictures {
    /// A new decoder on `threads` threads. AV1 in Matroska and MP4 keeps its sequence header in
    /// the track's av1C (AV1 Codec ISO Media File Format Binding 2.3: 4 bytes, marker 1 and version
    /// 1, then the configOBUs): given to the decoder first, as a stream whose key frame leaves it
    /// out must still be read. A broken av1C is passed over (the stream's own header then counts).
    fn new(codec: &str, private: &[u8], threads: usize) -> Pictures {
        if is_av1(codec) {
            let mut d = phai_video::av1::Decoder::new();
            d.set_threads(threads);
            if private.len() > 4 && private[0] == 0x81 {
                let _ = d.decode(&private[4..]);
            }
            Pictures::Av1(d)
        } else if is_h264(codec) {
            // MP4's avcC and Matroska's CodecPrivate (ISO/IEC 14496-15 5.3.3, version 1): the
            // NAL units' length size and the SPS and PPS; without one the packets are Annex B.
            // A broken avcC is passed over: the stream's own SPS and PPS then count.
            let mut d = phai_video::h264::Decoder::new();
            d.set_threads(threads);
            if private.first() == Some(&1) {
                let _ = d.set_avcc(private);
            }
            Pictures::H264(d)
        } else {
            let mut d = phai_video::vp9::Decoder::new();
            d.set_threads(threads);
            Pictures::Vp9(d)
        }
    }

    fn decode(&mut self, data: &[u8]) -> Result<Vec<phai_video::vp9::Frame>, phai_video::Error> {
        match self {
            Pictures::Vp9(d) => d.decode(data),
            Pictures::Av1(d) => d.decode(data),
            Pictures::H264(d) => d.decode(data),
        }
    }

    /// Whether a packet may be left out and the others still come out right (H.264 says so of each picture).
    fn disposable(&self, data: &[u8]) -> bool {
        match self {
            Pictures::H264(d) => d.disposable(data),
            _ => false,
        }
    }

    /// The frames still held for their turn at the end of the film (H.264 keeps pictures for
    /// output order, C.4.5.3); VP9 and AV1 hold none.
    fn flush(&mut self) -> Vec<phai_video::vp9::Frame> {
        match self {
            Pictures::H264(d) => d.flush(),
            _ => Vec::new(),
        }
    }

    /// Whether frames come out in another order than the packets go in (H.264's B pictures):
    /// then each frame's time is the earliest packet time not yet given to a frame, as
    /// presentation order is time order (ISO/IEC 14496-15, Matroska's timestamps).
    fn reorders(&self) -> bool {
        matches!(self, Pictures::H264(_))
    }
}

/// Packet times waiting for their frames, earliest first, for a decoder that reorders. It never
/// holds more than `TIMES_AT_MOST`: a packet that made no frame (broken, or a stream's own
/// non-shown picture) would otherwise leave its time behind for good.
#[derive(Default)]
struct Times(std::collections::BinaryHeap<std::cmp::Reverse<u64>>);

const TIMES_AT_MOST: usize = 64;

impl Times {
    fn push(&mut self, t: u64) {
        self.0.push(std::cmp::Reverse(t));
        while self.0.len() > TIMES_AT_MOST {
            self.0.pop();
        }
    }

    /// The time of the next frame out; `fallback` when none is waiting.
    fn next(&mut self, fallback: u64) -> u64 {
        self.0.pop().map_or(fallback, |r| r.0)
    }
}

/// A codec's name for people.
pub fn codec_name(codec: &str) -> &str {
    match codec {
        "V_VP9" | "vp09" | "VP90" => "VP9",
        "V_VP8" | "vp08" | "VP80" => "VP8",
        "V_AV1" | "av01" | "AV01" => "AV1",
        "V_MPEG4/ISO/AVC" | "avc1" | "avc3" => "H.264",
        "V_MPEGH/ISO/HEVC" | "hvc1" | "hev1" => "H.265",
        "V_MPEG2" | "mp2v" => "MPEG-2",
        "V_MPEG4/ISO/ASP" | "mp4v" => "MPEG-4",
        "V_THEORA" => "Theora",
        "A_OPUS" | "Opus" => "Opus",
        "A_VORBIS" => "Vorbis",
        "A_FLAC" | "fLaC" => "FLAC",
        "A_MPEG/L3" | ".mp3" => "MP3",
        "A_AC3" | "ac-3" => "AC-3",
        "A_EAC3" | "ec-3" => "E-AC-3",
        "S_TEXT/UTF8" => "SRT",
        "S_TEXT/ASS" | "S_TEXT/SSA" => "ASS",
        "S_TEXT/WEBVTT" => "WebVTT",
        "S_HDMV/PGS" => "PGS (รูป)",
        "S_VOBSUB" => "VobSub (รูป)",
        c if c.starts_with("A_AAC") || c == "mp4a" => "AAC",
        c if c.starts_with("A_DTS") => "DTS",
        c => c,
    }
}

/// The preferred track of `kind`: Thai first, then the file's default, then the first.
fn choose(tracks: &[Track], kind: Kind, playable: impl Fn(&Track) -> bool) -> Option<u32> {
    let of: Vec<&Track> = tracks.iter().filter(|t| t.kind == kind && playable(t)).collect();
    let thai = |t: &&&Track| matches!(t.language.as_str(), "th" | "tha" | "thai" | "th-TH");
    of.iter().find(thai).or(of.first()).map(|t| t.id)
}

impl Engine {
    /// Opens `path` and starts playing it at `at_ns` (paused when `paused`), its sound through
    /// what `open_sink` opens (None: no sound, as in the tests), its frames at `target` device
    /// pixels. Why not, in Thai, when the file cannot be read at all.
    pub fn open(path: &Path, at_ns: u64, paused: bool, target: (usize, usize), volume: f32, open_sink: Option<Opener>) -> Result<Engine, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("เปิดไฟล์ไม่ได้: {e}"))?;
        let dm = Demuxer::open(std::io::BufReader::with_capacity(1 << 16, file)).map_err(|e| format!("อ่านไฟล์นี้ไม่ได้: {e}"))?;
        let tracks = dm.tracks().to_vec();
        let video = choose(&tracks, Kind::Video, |_| true);
        let audio = choose(&tracks, Kind::Audio, |t| phai_audio::codec::open(&t.codec, &t.private, t.rate, t.channels).is_ok()).or_else(|| choose(&tracks, Kind::Audio, |_| true));
        // subtitles chosen only when they are Thai (a film's own language needs none)
        let subs = tracks.iter().find(|t| t.kind == Kind::Subtitle && matches!(t.language.as_str(), "th" | "tha")).map(|t| t.id);
        let info = Info { path: path.to_path_buf(), format: dm.format().to_string(), duration_ns: dm.duration_ns(), tracks, track_info: dm.track_info().to_vec(), video, audio, subs };
        let waits = has_picture(&info.tracks, video);
        let shared = Arc::new(Shared {
            gen: AtomicU64::new(1),
            paused: AtomicBool::new(paused),
            clock: Mutex::new(Clock { base: at_ns, at: Instant::now(), running: !paused && !waits, speed: 1.0 }),
            waiting: Mutex::new(waits.then(Instant::now)),
            sound_clock: AtomicBool::new(false),
            frames: Mutex::new(Default::default()),
            target: Mutex::new(target),
            raw: AtomicBool::new(false),
            volume: AtomicU32::new(volume.to_bits()),
            cues: Mutex::new(Vec::new()),
            notes: Mutex::new(Vec::new()),
            read_all: AtomicBool::new(false),
            video_done: AtomicBool::new(video.is_none()),
            pace: AtomicU32::new(PACE.to_bits()),
            dropped: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        });
        let (orders, order_rx) = mpsc::channel();
        let (vtx, vrx) = mpsc::sync_channel::<Item>(VIDEO_DEPTH);
        let (atx, arx) = mpsc::sync_channel::<Item>(AUDIO_DEPTH);
        // the picture's decoder
        if let Some(v) = video.and_then(|id| info.tracks.iter().find(|t| t.id == id)).cloned() {
            if picture_codec_read(&v.codec) {
                let sh = shared.clone();
                let ti = info.tracks.iter().position(|t| t.id == v.id).and_then(|i| info.track_info.get(i)).cloned().unwrap_or_default();
                std::thread::Builder::new().name("phai-player video".into()).spawn(move || picture_thread(sh, vrx, &v, ti.colour, ti.display)).map_err(|e| e.to_string())?;
            } else {
                shared.notes.lock().unwrap_or_else(|e| e.into_inner()).push(Note::NoPicture(format!("ยังแสดงภาพแบบ {} ไม่ได้ (ตัวถอดรหัสของไผ่กำลังเขียนอยู่) เสียงและคำบรรยายยังเล่นได้", codec_name(&v.codec))));
                shared.video_done.store(true, Ordering::Relaxed);
            }
        }
        // the sound
        let title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // a sound thread while the film has sound and there is a way to play it (none in the tests:
        // the reader then leaves the sound out); it lives as long as the film, whatever track
        if let (true, Some(opener)) = (info.tracks.iter().any(|t| t.kind == Kind::Audio), open_sink) {
            let sh = shared.clone();
            let a = audio.and_then(|id| info.tracks.iter().find(|t| t.id == id)).cloned();
            std::thread::Builder::new().name("phai-player sound".into()).spawn(move || sound_thread(sh, arx, a, opener, title)).map_err(|e| e.to_string())?;
        } else {
            drop(arx);
        }
        let sh = shared.clone();
        let (v_id, a_id, s_id) = (video, audio, subs);
        std::thread::Builder::new()
            .name("phai-player reader".into())
            .spawn(move || reader_thread(sh, dm, order_rx, vtx, atx, v_id, a_id, s_id, at_ns))
            .map_err(|e| e.to_string())?;
        Ok(Engine { shared, orders, info, shown: None, ended: false, traced: None, jumped: None })
    }

    /// Where the film is now (ns).
    pub fn position(&self) -> u64 {
        let at = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner()).now();
        // never past the film's end (the clock runs on while its last frame is shown)
        if self.info.duration_ns > 0 {
            at.min(self.info.duration_ns)
        } else {
            at
        }
    }

    pub fn paused(&self) -> bool {
        self.shared.paused.load(Ordering::Relaxed)
    }

    pub fn set_paused(&mut self, p: bool) {
        self.shared.paused.store(p, Ordering::Relaxed);
        let waits = self.shared.settle();
        let mut c = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner());
        let now = c.now();
        c.running = !p && !waits;
        c.set(now);
    }

    /// Plays at `speed` (0.25 to 4): the sound is left out at any speed but 1 (it would be
    /// higher or lower; a speed that keeps the voice is to come), the clock is the wall's.
    pub fn set_speed(&mut self, speed: f64) {
        let mut c = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner());
        let now = c.now();
        c.speed = speed.clamp(0.25, 4.0);
        c.set(now);
    }

    pub fn speed(&self) -> f64 {
        self.shared.clock.lock().unwrap_or_else(|e| e.into_inner()).speed
    }

    /// The volume as heard (mix::loud of the slider and mute): more than 1 is louder than the film.
    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.to_bits(), Ordering::Relaxed);
    }

    /// Jumps to `ns` (within the film).
    pub fn seek(&mut self, ns: u64) {
        self.seek_as(ns, Land::There);
    }

    /// A jump, landing as `how` says.
    pub fn seek_as(&mut self, ns: u64, how: Land) {
        let ns = if self.info.duration_ns > 0 { ns.min(self.info.duration_ns.saturating_sub(1)) } else { ns };
        self.shared.gen.fetch_add(1, Ordering::SeqCst);
        self.shared.frames.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.shared.read_all.store(false, Ordering::Relaxed);
        let no_picture = !has_picture(&self.info.tracks, self.info.video);
        self.shared.video_done.store(no_picture, Ordering::Relaxed);
        self.shared.sound_clock.store(false, Ordering::Relaxed);
        // the lock of `waiting` before the clock's, as `settle` takes them
        *self.shared.waiting.lock().unwrap_or_else(|e| e.into_inner()) = (!no_picture).then(Instant::now);
        {
            let mut c = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner());
            c.set(ns);
            c.running = no_picture && !self.paused();
        }
        self.ended = false;
        self.jumped = Some(Instant::now());
        let _ = self.orders.send(Order::Seek(ns, how));
    }

    /// Whether the picture of the last jump is shown (or none is to come).
    pub fn arrived(&self) -> bool {
        self.shared.video_done.load(Ordering::Relaxed) || self.shown.as_ref().is_some_and(|s| s.gen == self.shared.gen.load(Ordering::SeqCst))
    }

    /// Another sound track (None: none), from where the film is.
    pub fn set_audio(&mut self, id: Option<u32>) {
        self.info.audio = id;
        let _ = self.orders.send(Order::Audio(id));
        let at = self.position();
        self.seek(at);
    }

    /// Another of the film's subtitle tracks (None: none).
    pub fn set_subs(&mut self, id: Option<u32>) {
        self.info.subs = id;
        self.shared.cues.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let _ = self.orders.send(Order::Subs(id));
        let at = self.position();
        self.seek(at);
    }

    /// The size (device pixels) the next frames are made at.
    pub fn set_target(&self, w: usize, h: usize) {
        *self.shared.target.lock().unwrap_or_else(|e| e.into_inner()) = (w, h);
    }

    /// Frames from now on as the desktop takes them ([`Shown`]'s `raw`), or in pixels.
    pub fn set_raw(&self, on: bool) {
        self.shared.raw.store(on, Ordering::Relaxed);
    }

    /// The film's own cues (subtitle tracks in it) at `ns`.
    pub fn cues_at(&self, ns: u64) -> Vec<Cue> {
        let cues = self.shared.cues.lock().unwrap_or_else(|e| e.into_inner());
        // in order of start: those begun, the last few looked at (a cue lasts seconds, not hours)
        let n = cues.partition_point(|c| c.start_ns <= ns);
        let mut v: Vec<Cue> = cues[..n].iter().rev().take(32).filter(|c| ns < c.end_ns).cloned().collect();
        v.reverse();
        v
    }

    /// What the engine has to say since last asked.
    pub fn notes(&self) -> Vec<Note> {
        std::mem::take(&mut *self.shared.notes.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Frames dropped as too late so far.
    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// Takes the frame whose time has come (dropping those too late): true when the frame shown
    /// changed. `step`: the next frame now, whatever the clock (one frame at a time, paused).
    pub fn tick(&mut self, step: bool) -> bool {
        self.trace();
        self.shared.settle();
        let gen = self.shared.gen.load(Ordering::SeqCst);
        let mut frames = self.shared.frames.lock().unwrap_or_else(|e| e.into_inner());
        frames.retain(|f| f.gen == gen);
        if step {
            if let Some(f) = frames.pop_front() {
                drop(frames);
                self.shared.clock.lock().unwrap_or_else(|e| e.into_inner()).set(f.pts);
                self.shown = Some(f);
                return true;
            }
            return false;
        }
        let now = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner()).now();
        // nothing shown yet after a jump: the first frame at once (a still while paused)
        let first = self.shown.as_ref().is_none_or(|s| s.gen != gen);
        // paused: the picture stands, though it was behind the sound and has some way to the clock's time: it went on for
        // up to two seconds after the button was pressed (the Dell, 2026-12-28)
        if !first && self.paused() {
            return false;
        }
        let mut changed = false;
        while let Some(f) = frames.front() {
            if f.pts > now && !(first && !changed) {
                break;
            }
            let f = frames.pop_front().expect("front");
            if let Some(next) = frames.front() {
                if next.pts + LATE <= now && !first {
                    self.shared.dropped.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            }
            if let (true, Some(t)) = (first, self.jumped.take()) {
                if std::env::var_os("PHAI_PLAYER_TRACE").is_some() {
                    eprintln!("phai-player: a jump's picture, of {} ms, after {} ms", f.pts / 1_000_000, t.elapsed().as_millis());
                }
            }
            self.shown = Some(f);
            changed = true;
            if first {
                break;
            }
        }
        changed
    }

    /// Whether the film has played to its end.
    pub fn ended(&mut self) -> bool {
        if self.ended {
            return true;
        }
        if self.paused() || !self.shared.read_all.load(Ordering::Relaxed) || !self.shared.frames.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return false;
        }
        let at = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner()).now();
        let len = self.info.duration_ns;
        // the picture decoded to its last frame, and that frame shown; or the clock past the
        // film's end (a film with no picture, or a picture decoder that said nothing): the end
        let pictures_done = self.shared.video_done.load(Ordering::Relaxed) && (self.info.video.is_some() || len == 0 || at + 50_000_000 >= len);
        if pictures_done || (len > 0 && at >= len + 500_000_000) {
            self.ended = true;
        }
        self.ended
    }

    /// What the engine is doing, once a second on stderr, when PHAI_PLAYER_TRACE is set.
    fn trace(&mut self) {
        if std::env::var_os("PHAI_PLAYER_TRACE").is_none() || self.traced.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.traced = Some(Instant::now());
        let sh = &self.shared;
        eprintln!(
            "phai-player: at {} ms of {} (sound clock {}), {} frames ready, shown {:?}, read all {}, pictures done {}, dropped {}, gen {}, pace {:.2}",
            self.shared.clock.lock().unwrap_or_else(|e| e.into_inner()).now() / 1_000_000,
            self.info.duration_ns / 1_000_000,
            sh.sound_clock.load(Ordering::Relaxed),
            sh.frames.lock().unwrap_or_else(|e| e.into_inner()).len(),
            self.shown.as_ref().map(|f| f.pts / 1_000_000),
            sh.read_all.load(Ordering::Relaxed),
            sh.video_done.load(Ordering::Relaxed),
            sh.dropped.load(Ordering::Relaxed),
            sh.gen.load(Ordering::SeqCst),
            f32::from_bits(sh.pace.load(Ordering::Relaxed)),
        );
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.gen.fetch_add(1, Ordering::SeqCst);
    }
}

/// Sends `item` unless the engine stops or jumps meanwhile (a full channel is waited on in
/// short steps, so a jump never waits for a decoder).
/// False when nobody takes them any more (that decoder has ended): the reader then leaves that
/// kind out and the rest of the film goes on.
fn send(sh: &Shared, tx: &SyncSender<Item>, mut item: Item, gen: u64) -> bool {
    loop {
        match tx.try_send(item) {
            Ok(()) => return true,
            Err(mpsc::TrySendError::Disconnected(_)) => return false,
            Err(mpsc::TrySendError::Full(back)) => {
                if sh.stop.load(Ordering::Relaxed) || sh.gen.load(Ordering::SeqCst) != gen {
                    return true;
                }
                item = back;
                std::thread::sleep(Duration::from_millis(4));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn reader_thread<R: std::io::Read + std::io::Seek>(sh: Arc<Shared>, mut dm: Demuxer<R>, orders: Receiver<Order>, vtx: SyncSender<Item>, atx: SyncSender<Item>, video: Option<u32>, mut audio: Option<u32>, mut subs: Option<u32>, start: u64) {
    let tracks = dm.tracks().to_vec();
    // whether the picture's and the sound's decoders still take packets
    let (mut v_on, mut a_on) = (true, true);
    let mut gen = sh.gen.load(Ordering::SeqCst);
    let mut seek_to = Some((start, Land::There)).filter(|s| s.0 > 0);
    let mut at_end = false;
    let mut errors = 0;
    loop {
        if sh.stop.load(Ordering::Relaxed) {
            return;
        }
        // orders: the last jump wins
        loop {
            match orders.try_recv() {
                Ok(Order::Seek(ns, how)) => seek_to = Some((ns, how)),
                Ok(Order::Audio(a)) => {
                    audio = a;
                    if let Some(t) = a.and_then(|id| tracks.iter().find(|t| t.id == id)) {
                        a_on = a_on && send(&sh, &atx, Item::Track(Box::new(t.clone())), gen);
                    }
                }
                Ok(Order::Subs(s)) => subs = s,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if let Some((asked, how)) = seek_to.take() {
            gen = sh.gen.load(Ordering::SeqCst);
            let key = video.or(audio).unwrap_or(0);
            let before = dm.seek(asked, key).unwrap_or(0);
            let pace = f32::from_bits(sh.pace.load(Ordering::Relaxed)) as f64;
            let ns = landing(asked, how, before, || dm.seek(asked + LOOK_ON, key).unwrap_or(before), pace);
            // looking for the later one moved the file's place
            if let Land::From(_) = how {
                let _ = dm.seek(ns, key);
            }
            if ns != asked {
                let mut c = sh.clock.lock().unwrap_or_else(|e| e.into_inner());
                // unless another jump came meanwhile
                if sh.gen.load(Ordering::SeqCst) == gen {
                    c.set(ns);
                }
            }
            at_end = false;
            sh.read_all.store(false, Ordering::Relaxed);
            v_on = v_on && send(&sh, &vtx, Item::Flush(gen, ns), gen);
            a_on = a_on && send(&sh, &atx, Item::Flush(gen, ns), gen);
        }
        if at_end {
            // wait for a jump (back) or the end of the film
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        match dm.next() {
            None => {
                at_end = true;
                sh.read_all.store(true, Ordering::Relaxed);
                v_on = v_on && send(&sh, &vtx, Item::End(gen), gen);
                a_on = a_on && send(&sh, &atx, Item::End(gen), gen);
            }
            Some(Err(e)) => {
                errors += 1;
                if errors > 64 {
                    sh.notes.lock().unwrap_or_else(|e| e.into_inner()).push(Note::Damaged(format!("ไฟล์เสียหาย อ่านต่อไม่ได้: {e}")));
                    at_end = true;
                    sh.read_all.store(true, Ordering::Relaxed);
                    v_on = v_on && send(&sh, &vtx, Item::End(gen), gen);
                    a_on = a_on && send(&sh, &atx, Item::End(gen), gen);
                }
            }
            Some(Ok(p)) => {
                errors = 0;
                if Some(p.track) == video {
                    v_on = v_on && send(&sh, &vtx, Item::Packet(gen, p), gen);
                } else if Some(p.track) == audio {
                    a_on = a_on && send(&sh, &atx, Item::Packet(gen, p), gen);
                } else if Some(p.track) == subs {
                    let codec = tracks.iter().find(|t| t.id == p.track).map(|t| t.codec.as_str()).unwrap_or("");
                    if let Some(cue) = subtitle::packet_cue(codec, &p.data, p.pts_ns, p.duration_ns.unwrap_or(0)) {
                        add_cue(&mut sh.cues.lock().unwrap_or_else(|e| e.into_inner()), cue);
                    }
                }
            }
        }
    }
}

/// How long a subtitle block with no duration lasts at most (until the next one, else this).
const CUE_FOR: u64 = 5_000_000_000;

/// A cue of the film's own track kept in order of start: in the file's order it is added at the
/// end; read again after a jump back it is there already and not added twice; a block with no
/// duration lasts until the next cue (at most [`CUE_FOR`]). At most [`MOST_CUES`].
fn add_cue(cues: &mut Vec<Cue>, mut cue: Cue) {
    if cue.end_ns <= cue.start_ns {
        cue.end_ns = cue.start_ns + CUE_FOR;
    }
    let i = cues.partition_point(|c| c.start_ns <= cue.start_ns);
    if cues[..i].iter().rev().take_while(|c| c.start_ns == cue.start_ns).any(|c| c.lines == cue.lines) {
        return;
    }
    if cues.len() >= MOST_CUES {
        return;
    }
    // one with no duration of its own ends where the next begins
    if i > 0 && cues[i - 1].end_ns == cues[i - 1].start_ns + CUE_FOR && cues[i - 1].start_ns < cue.start_ns {
        cues[i - 1].end_ns = cues[i - 1].end_ns.min(cue.start_ns);
    }
    cues.insert(i, cue);
}

/// A picture that cannot keep up still moves: a late frame is made into pixels when none has been for this long, a quarter
/// of the time at most going into them, so the rest is the decoder's to catch up with. It was every 300 ms whatever a frame
/// cost: a film the decoder only just kept up with, 100 ms late for good, was shown at 2.5 pictures a second (the Dell, 2026-12-28).
fn still_at_most(cost: Duration) -> Duration {
    (cost * 4).clamp(Duration::from_millis(40), Duration::from_millis(300))
}

/// Decoding and turning into pixels, timed: `phai-player --bench FILM WxH SECONDS` (on the machine itself), from the key frame
/// at or before that time (a film's first pictures are often black, and say little).
pub fn bench(path: &Path, w: usize, h: usize, from_s: u64) -> Result<String, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut dm = Demuxer::open(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
    let t = dm.tracks().iter().find(|t| t.kind == Kind::Video).ok_or("no picture")?.clone();
    if !picture_codec_read(&t.codec) {
        return Err(format!("{} is not read yet", codec_name(&t.codec)));
    }
    let v = t.id;
    if from_s > 0 {
        dm.seek(from_s * 1_000_000_000, v).map_err(|e| e.to_string())?;
    }
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 12);
    let mut dec = Pictures::new(&t.codec, &t.private, threads);
    let (mut td, mut tp, mut n) = (Duration::ZERO, Duration::ZERO, 0u32);
    let mut px = vec![0u8; w * h * 4];
    let all = Instant::now();
    for p in dm.by_ref().flatten().filter(|p| p.track == v).take(150) {
        let t = Instant::now();
        let frames = dec.decode(&p.data).map_err(|e| e.to_string())?;
        td += t.elapsed();
        for f in frames {
            let t = Instant::now();
            phai_video::picture::draw_rgba(&phai_video::picture::Planes::from(&f), &mut px, w, h, w, threads);
            tp += t.elapsed();
            n += 1;
        }
    }
    for f in dec.flush() {
        let t = Instant::now();
        phai_video::picture::draw_rgba(&phai_video::picture::Planes::from(&f), &mut px, w, h, w, threads);
        tp += t.elapsed();
        n += 1;
    }
    // the decoder works ahead on its own threads while pixels are made, so only the whole is a true time
    let whole = all.elapsed();
    Ok(format!("{n} frames in {whole:?}: {:?} a frame in all, on {threads} threads (waiting for the decoder {:?}, to {w} x {h} pixels {:?})", whole / n.max(1), td / n.max(1), tp / n.max(1)))
}

/// The memory of the pictures made, used again once the window has let go of one: a picture is some megabytes, and new
/// memory for each is a fault for every page of it.
#[derive(Default)]
struct Paper(Vec<Arc<[u8]>>);

impl Paper {
    /// Memory for `len` bytes, whatever they held, that no one else has.
    fn take(&mut self, len: usize) -> Arc<[u8]> {
        self.0.retain(|a| a.len() == len);
        match self.0.iter().position(|a| Arc::strong_count(a) == 1) {
            Some(i) => self.0.swap_remove(i),
            None => vec![0; len].into(),
        }
    }

    /// A picture on its way to the window, remembered; never more than the queue and the window hold.
    fn keep(&mut self, a: &Arc<[u8]>) {
        if self.0.len() < FRAMES + 3 {
            self.0.push(a.clone());
        }
    }
}

fn picture_thread(sh: Arc<Shared>, rx: Receiver<Item>, track: &Track, colour: phai_video::demux::Colour, display: Option<(u32, u32)>) {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 12);
    // the tile columns and the loop filter on threads (VP9 1080p: 16 -> 41-63 frames a second)
    let mut dec = Pictures::new(&track.codec, &track.private, threads);
    let mut gen = 0u64;
    let mut not_before = 0u64;
    let mut paper = Paper::default();
    // when a frame was last made into pixels, and what that took
    let mut made = Instant::now();
    let mut cost = Duration::from_millis(20);
    // packet times waiting for their frames (H.264: frames come out in presentation order)
    let mut times = Times::default();
    // too far behind: everything up to the next key frame is passed over
    let mut to_key = false;
    let mut run = Run::default();
    while let Ok(item) = rx.recv() {
        if sh.stop.load(Ordering::Relaxed) {
            return;
        }
        match item {
            Item::Flush(g, ns) => {
                gen = g;
                not_before = ns;
                run = Run::default();
                dec = Pictures::new(&track.codec, &track.private, threads);
                times = Times::default();
                to_key = false;
                sh.video_done.store(false, Ordering::Relaxed);
            }
            Item::End(g) => {
                if g == gen || gen == 0 {
                    // the pictures still held for output order are the film's last frames
                    let mut last = 0;
                    for f in dec.flush() {
                        last = times.next(last);
                        let mut v = View { sh: &sh, g, not_before, made: &mut made, cost: &mut cost, paper: &mut paper, colour: &colour, display, threads };
                        if !v.show(&f, last) {
                            return;
                        }
                    }
                    sh.video_done.store(true, Ordering::Relaxed);
                }
            }
            Item::Track(_) => {}
            Item::Packet(g, p) => {
                if gen == 0 {
                    gen = g;
                }
                if g != sh.gen.load(Ordering::SeqCst) || g != gen {
                    continue;
                }
                let paused = sh.paused.load(Ordering::Relaxed);
                let now = sh.clock.lock().unwrap_or_else(|e| e.into_inner()).now();
                match behind(now, p.pts_ns, not_before, p.keyframe, to_key, paused) {
                    Behind::FromKey => {
                        dec = Pictures::new(&track.codec, &track.private, threads);
                        times = Times::default();
                        to_key = false;
                    }
                    Behind::ToKey => {
                        to_key = true;
                        sh.dropped.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    Behind::Late if dec.disposable(&p.data) => {
                        sh.dropped.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    Behind::Late | Behind::No => {}
                }
                let reorders = dec.reorders();
                if reorders {
                    times.push(p.pts_ns);
                }
                if let Some(now) = run.packet(p.pts_ns) {
                    sh.pace.store(now.to_bits(), Ordering::Relaxed);
                }
                let Ok(frames) = dec.decode(&p.data) else { continue };
                for f in frames {
                    let pts = if reorders { times.next(p.pts_ns) } else { p.pts_ns };
                    let mut v = View { sh: &sh, g, not_before, made: &mut made, cost: &mut cost, paper: &mut paper, colour: &colour, display, threads };
                    if !v.show(&f, pts) {
                        return;
                    }
                    // the queue is full: from here on the time is the film's, no longer the machine's
                    if sh.frames.lock().unwrap_or_else(|e| e.into_inner()).len() >= FRAMES {
                        if let Some(now) = run.over() {
                            sh.pace.store(now.to_bits(), Ordering::Relaxed);
                        }
                    }
                }
            }
        }
    }
}

/// How fast the picture's packets go when nothing holds them: the first ones after a jump, by the wall's clock (the decoder
/// works ahead on threads of its own, so the time of a call to it says little).
#[derive(Default)]
struct Run {
    since: Option<Instant>,
    first: u64,
    last: u64,
    packets: u32,
    done: bool,
}

impl Run {
    /// A packet is about to be decoded. The time needed for a second of film, in seconds, when enough have gone by.
    fn packet(&mut self, pts: u64) -> Option<f32> {
        if self.done {
            return None;
        }
        if self.packets >= 48 {
            return self.over();
        }
        if self.since.is_none() {
            (self.since, self.first, self.last) = (Some(Instant::now()), pts, pts);
        }
        self.packets += 1;
        (self.first, self.last) = (self.first.min(pts), self.last.max(pts));
        None
    }

    /// Something holds the packets now.
    fn over(&mut self) -> Option<f32> {
        if self.done || self.packets < 8 {
            return None;
        }
        self.done = true;
        let of = (self.last - self.first) as f64;
        let took = self.since?.elapsed().as_nanos() as f64;
        (of > 0.0).then_some((took / of) as f32)
    }
}

#[derive(Debug, PartialEq)]
enum Behind {
    No,
    /// Its time has gone: decoded only when others are made from it.
    Late,
    /// Passed over until a key frame.
    ToKey,
    /// The key frame waited for.
    FromKey,
}

/// What is done with the picture's packet of time `pts` when the film is at `now`. One before the time jumped to
/// (`not_before`) is on its way there, however far behind.
/// `paused`: there is time to come to where the film stands, so nothing others need is passed over.
fn behind(now: u64, pts: u64, not_before: u64, key: bool, to_key: bool, paused: bool) -> Behind {
    let far = !paused && pts >= not_before && pts + FAR_BEHIND < now;
    match (to_key || far, key) {
        (true, false) => Behind::ToKey,
        (true, true) if to_key => Behind::FromKey,
        _ if pts + LATE < now => Behind::Late,
        _ => Behind::No,
    }
}

/// What the picture thread needs to turn one decoded frame into a shown one.
struct View<'a> {
    sh: &'a Shared,
    g: u64,
    not_before: u64,
    made: &'a mut Instant,
    cost: &'a mut Duration,
    paper: &'a mut Paper,
    colour: &'a phai_video::demux::Colour,
    display: Option<(u32, u32)>,
    threads: usize,
}

impl View<'_> {
    /// The frame at `pts` into pixels and onto the queue, or passed over when it is before the
    /// time jumped to or already too late. False when the player is stopping.
    fn show(&mut self, f: &phai_video::vp9::Frame, pts: u64) -> bool {
        let sh = self.sh;
        // before the time jumped to: decoded (it is a reference) but not shown,
        // but for the last one before it (a jump between key frames shows where it is)
        if pts + LATE < self.not_before {
            return true;
        }
        // already too late to show (the picture behind the sound): decoded, as the next
        // frames are made from it, but not turned into pixels, which is the dear part
        let now = sh.clock.lock().unwrap_or_else(|e| e.into_inner()).now();
        // (paused, the window's picture stands: those on the way to the clock's time are never seen)
        if pts + LATE < now && (sh.paused.load(Ordering::Relaxed) || self.made.elapsed() < still_at_most(*self.cost)) {
            sh.dropped.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        *self.made = Instant::now();
        let planes = phai_video::picture::Planes::from(f).with_colour(self.colour, self.display);
        let (tw, th) = *sh.target.lock().unwrap_or_else(|e| e.into_inner());
        let (w, h) = if tw == 0 || th == 0 { (f.display_width as usize, f.display_height as usize) } else { (tw, th) };
        if w == 0 || h == 0 || w * h > 1 << 26 {
            return true;
        }
        let raw = sh.raw.load(Ordering::Relaxed) && planes.is_plain();
        let (w, h) = if raw { (planes.w, planes.h) } else { (w, h) };
        let mut px = self.paper.take(if raw { w * h * 3 / 2 } else { w * h * 4 });
        if let Some(px) = Arc::get_mut(&mut px) {
            if raw {
                planes.nv12(px);
            } else {
                phai_video::picture::draw_rgba(&planes, px, w, h, w, self.threads);
            }
        }
        self.paper.keep(&px);
        *self.cost = self.made.elapsed();
        let shown = Shown { gen: self.g, pts, w, h, px, raw, number: MADE.fetch_add(1, Ordering::Relaxed) };
        // wait for room (or a jump, or the end)
        loop {
            if sh.stop.load(Ordering::Relaxed) {
                return false;
            }
            if sh.gen.load(Ordering::SeqCst) != self.g {
                return true;
            }
            let mut q = sh.frames.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() < FRAMES {
                q.push_back(shown);
                return true;
            }
            drop(q);
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}

/// A sound track's decoder, or why there is none (said once).
fn sound_decoder(sh: &Shared, track: Option<&Track>) -> Option<phai_audio::codec::Packets> {
    let t = track?;
    match phai_audio::codec::open(&t.codec, &t.private, t.rate, t.channels) {
        Ok(d) => Some(d),
        Err(e) => {
            sh.notes.lock().unwrap_or_else(|e| e.into_inner()).push(Note::NoSound(format!("ยังเล่นเสียงแบบ {} ไม่ได้ ({e}) ภาพยังเล่นได้", codec_name(&t.codec))));
            None
        }
    }
}

/// The sound: lives as long as the film, whatever its track (one that cannot be decoded, or no
/// device to play it on, and its packets are taken and left unplayed, so the reader never waits).
fn sound_thread(sh: Arc<Shared>, rx: Receiver<Item>, track: Option<Track>, mut opener: Opener, title: String) {
    let mut dec = sound_decoder(&sh, track.as_ref());
    let mut sink: Option<Box<dyn Sink>> = None;
    let mut sink_for = 0u32;
    // no device (said once): the picture plays on the wall's clock
    let mut no_device = false;
    let mut resample = mix::Rate::new(1, 1);
    // a film of many channels, made louder (and for how many, at what rate)
    let mut louder: Option<mix::Louder> = None;
    let mut louder_for = (0u32, 0u32);
    let mut gen = 0u64;
    let mut not_before = 0u64;
    // the time (ns) of the end of what was written to the device
    let mut written_end = 0u64;
    let mut held = false;
    // a packet come while held, kept until the sound goes on
    let mut kept: Option<Item> = None;
    loop {
        let item = match kept.take() {
            Some(i) => Some(i),
            None => match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(i) => Some(i),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        if sh.stop.load(Ordering::Relaxed) {
            return;
        }
        // pause: the device corked, the clock still
        let paused = sh.paused.load(Ordering::Relaxed);
        if paused != held {
            held = paused;
            if let Some(s) = &mut sink {
                s.pause(paused);
            }
        }
        // just jumped: the sound waits for the picture
        let waits = sh.settle();
        // held: nothing written (the write would wait for this very thread to let the device go on);
        // a jump still goes through, as the packets of before it are of another generation
        if (paused || waits) && matches!(&item, Some(Item::Packet(g, _)) if *g == sh.gen.load(Ordering::SeqCst)) {
            kept = item;
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        // the clock, from the device (while it plays at the film's own speed)
        if let Some(s) = &sink {
            let speed = sh.clock.lock().unwrap_or_else(|e| e.into_inner()).speed;
            if !paused && !waits && (speed - 1.0).abs() < 1e-6 && gen == sh.gen.load(Ordering::SeqCst) && written_end > 0 {
                let heard = written_end.saturating_sub((s.delay() * 1e9) as u64);
                if heard >= not_before {
                    sh.sound_clock.store(true, Ordering::Relaxed);
                    let mut c = sh.clock.lock().unwrap_or_else(|e| e.into_inner());
                    // follow the device only when they part (see DRIFT)
                    let now = c.now();
                    if heard.abs_diff(now) > DRIFT {
                        c.set(heard);
                    }
                }
            }
        }
        let Some(item) = item else { continue };
        match item {
            Item::Flush(g, ns) => {
                gen = g;
                not_before = ns;
                written_end = 0;
                if let Some(d) = &mut dec {
                    d.reset();
                }
                if let Some(l) = &mut louder {
                    l.reset();
                }
                if let Some(s) = &mut sink {
                    s.flush();
                }
            }
            Item::End(_) => {}
            Item::Track(t) => dec = sound_decoder(&sh, Some(&t)),
            Item::Packet(g, p) => {
                if gen == 0 {
                    gen = g;
                }
                if g != sh.gen.load(Ordering::SeqCst) || g != gen {
                    continue;
                }
                let Some(dec) = dec.as_mut() else { continue };
                if no_device {
                    continue;
                }
                let block = dec.decode(&p.data);
                if block.is_empty() || dec.channels == 0 {
                    continue;
                }
                let speed = sh.clock.lock().unwrap_or_else(|e| e.into_inner()).speed;
                let frames = block.len() / dec.channels as usize;
                let end = p.pts_ns + frames as u64 * 1_000_000_000 / dec.rate.max(1) as u64;
                if end <= not_before || (speed - 1.0).abs() > 1e-6 {
                    continue;
                }
                let mut st = mix::stereo(&block, dec.channels as usize);
                if louder_for != (dec.channels as u32, dec.rate) {
                    louder_for = (dec.channels as u32, dec.rate);
                    louder = Some(mix::Louder::new(1.0, dec.rate));
                }
                // more than the whole volume goes through what holds loud places under full
                let v = f32::from_bits(sh.volume.load(Ordering::Relaxed));
                if let Some(l) = &mut louder {
                    l.set_gain(mix::Louder::film(dec.channels as usize) * v.max(1.0));
                    l.run(&mut st);
                }
                // the part before the time jumped to is left out
                if p.pts_ns < not_before {
                    let skip = ((not_before - p.pts_ns) * dec.rate as u64 / 1_000_000_000) as usize;
                    st.drain(..(skip * 2).min(st.len()));
                }
                // the device opened at the track's rate (again when another track has another)
                if sink.is_none() || sink_for != dec.rate {
                    sink = None;
                    match opener(dec.rate, &title) {
                        Ok(s) => {
                            sink_for = dec.rate;
                            resample = mix::Rate::new(dec.rate.max(1), s.rate().max(1));
                            sink = Some(s);
                        }
                        Err(why) => {
                            sh.notes.lock().unwrap_or_else(|e| e.into_inner()).push(Note::NoSound(format!("ไม่มีอุปกรณ์เสียง: {why}")));
                            no_device = true;
                            continue;
                        }
                    }
                }
                let v = v.min(1.0);
                let mut out = resample.run(&st);
                for s in &mut out {
                    *s *= v;
                }
                if let Some(s) = &mut sink {
                    if s.write(&out).is_err() {
                        sink = None;
                        continue;
                    }
                }
                written_end = end;
            }
        }
    }
}

/// `ns` as people read a time: 1:02:03 or 2:03.
pub fn clock(ns: u64) -> String {
    let s = ns / 1_000_000_000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// B pictures: packets in decode order (I0 P3 B1 B2 P6 B4 B5), frames out in presentation
    /// order, each given the earliest time still waiting.
    #[test]
    fn late_pictures_are_still_shown_often() {
        let ms = Duration::from_millis;
        assert_eq!(still_at_most(ms(2)), ms(40));
        assert_eq!(still_at_most(ms(15)), ms(60));
        assert_eq!(still_at_most(ms(500)), ms(300));
    }

    #[test]
    fn a_picture_that_cannot_keep_up_never_holds_the_sound() {
        const S: u64 = 1_000_000_000;
        assert_eq!(behind(10 * S, 10 * S, 0, false, false, false), Behind::No);
        assert_eq!(behind(10 * S, 9 * S, 0, false, false, false), Behind::Late);
        assert_eq!(behind(10 * S, 9 * S, 0, true, false, false), Behind::Late);
        assert_eq!(behind(10 * S, 7 * S, 0, false, false, false), Behind::ToKey);
        assert_eq!(behind(10 * S, 11 * S, 0, false, true, false), Behind::ToKey, "nothing between can be made any more");
        assert_eq!(behind(10 * S, 11 * S, 0, true, true, false), Behind::FromKey);
        // a jump to 60 s lands on the key frame at 52: all of it is needed
        assert_eq!(behind(60 * S, 52 * S, 60 * S, false, false, false), Behind::Late);
        // a machine at half the film's speed, its key frames 10 s apart: never more behind than the queue holds
        let (mut now, mut to_key, mut worst, mut shown) = (0u64, false, 0, 0);
        for i in 0..24 * 600u64 {
            let pts = i * S / 24;
            now = now.max(pts.saturating_sub(S / 6));
            match behind(now, pts, 0, i % 240 == 0, to_key, false) {
                Behind::ToKey => to_key = true,
                b => {
                    to_key = to_key && b != Behind::FromKey;
                    now += S / 12;
                    shown += 1;
                }
            }
            worst = worst.max(now.saturating_sub(pts));
        }
        // two seconds late takes four to come to, then the way to the next key frame is passed over: about a fifth is seen
        assert!(worst < 3 * S && shown > 24 * 100, "{worst} {shown}");
        // paused: all that others need is decoded, up to where the film stands
        assert_eq!(behind(10 * S, 5 * S, 0, false, false, true), Behind::Late);
    }

    #[test]
    fn times_follow_presentation_order() {
        let mut t = Times::default();
        let mut out = Vec::new();
        // the decoder holds one picture back, so frame k comes out with packet k+1
        for (i, pts) in [0u64, 3, 1, 2, 6, 4, 5].into_iter().enumerate() {
            t.push(pts);
            if i > 0 {
                out.push(t.next(u64::MAX));
            }
        }
        out.push(t.next(u64::MAX));
        assert_eq!(out, [0, 1, 2, 3, 4, 5, 6]);
        // none waiting: the fallback
        assert_eq!(t.next(9), 9);
    }

    #[test]
    fn a_jump_lands_where_it_is_seen_at_once() {
        const S: u64 = 1_000_000_000;
        let at = |ns: u64, how, before: u64, after: u64, pace| landing(ns * S, how, before * S, || after * S, pace) / S;
        // the slider: always the key frame, except a film whose first one is late
        assert_eq!((at(60, Land::Key, 52, 62, 0.1), at(60, Land::Key, 60, 70, 1.0), at(0, Land::Key, 5, 5, 1.0)), (52, 60, 0));
        // a fast machine goes to the very time
        assert_eq!((at(60, Land::There, 52, 62, 0.1), at(60, Land::From(50 * S), 52, 62, 0.05)), (60, 60));
        // one that needs as long as the film: not eight seconds of waiting
        assert_eq!(at(60, Land::There, 52, 62, 1.0), 52);
        // ten on from 50: the nearest key frame past 50, never the one just seen
        assert_eq!(at(60, Land::From(50 * S), 52, 62, 1.0), 62);
        assert_eq!(at(60, Land::From(50 * S), 58, 68, 1.0), 58);
        assert_eq!(at(60, Land::From(50 * S), 50, 60, 1.0), 60);
        assert_eq!(at(60, Land::From(50 * S), 45, 45, 1.0), 60, "no key frame that way: the very time");
        // ten back from 50
        assert_eq!(at(40, Land::From(50 * S), 31, 41, 1.0), 41);
        assert_eq!(at(40, Land::From(50 * S), 38, 48, 1.0), 38);
        assert_eq!(at(40, Land::From(50 * S), 35, 50, 1.0), 35);
        // how fast it is, by the wall: 9 packets of 40 ms in at least 45 ms; told once
        let mut run = Run::default();
        for i in 0..9 {
            assert_eq!(run.packet(i * 40_000_000), None);
            std::thread::sleep(Duration::from_millis(5));
        }
        let pace = run.over().unwrap();
        assert!((0.14..3.0).contains(&pace), "{pace}");
        assert_eq!((run.over(), run.packet(1)), (None, None));
    }

    /// A film with no threads behind it: what the window does with the frames it is given.
    fn still_engine() -> Engine {
        let (orders, _) = mpsc::channel();
        let shared = Arc::new(Shared {
            gen: AtomicU64::new(1),
            paused: AtomicBool::new(false),
            clock: Mutex::new(Clock { base: 0, at: Instant::now(), running: false, speed: 1.0 }),
            waiting: Mutex::new(Some(Instant::now())),
            sound_clock: AtomicBool::new(false),
            frames: Default::default(),
            target: Mutex::new((0, 0)),
            raw: AtomicBool::new(false),
            volume: AtomicU32::new(0),
            cues: Default::default(),
            notes: Default::default(),
            read_all: AtomicBool::new(false),
            video_done: AtomicBool::new(false),
            pace: AtomicU32::new(PACE.to_bits()),
            dropped: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        });
        let video = Track { id: 1, kind: Kind::Video, codec: "V_VP9".into(), ..Track::default() };
        let info = Info { tracks: vec![video], video: Some(1), duration_ns: 100_000_000_000, ..Info::default() };
        Engine { shared, orders, info, shown: None, ended: false, traced: None, jumped: None }
    }

    fn frame(e: &Engine, ms: u64) {
        let gen = e.shared.gen.load(Ordering::SeqCst);
        e.shared.frames.lock().unwrap().push_back(Shown { gen, pts: ms * 1_000_000, w: 1, h: 1, px: vec![0; 4].into(), raw: false, number: 0 });
    }

    /// Paused, a picture two seconds behind the sound stands where it is; a jump while paused shows its still, and
    /// one frame more can be asked for.
    #[test]
    fn the_picture_stands_the_moment_it_is_paused() {
        let mut e = still_engine();
        assert!(!e.tick(false));
        frame(&e, 0);
        assert!(e.tick(false), "the first picture lets the film go on");
        e.shared.clock.lock().unwrap().set(2_000_000_000);
        (1..4).for_each(|i| frame(&e, i * 40));
        e.set_paused(true);
        for _ in 0..5 {
            assert!(!e.tick(false));
        }
        assert_eq!(e.shown.as_ref().unwrap().pts, 0);
        assert!(e.tick(true), "one frame on");
        e.seek_as(50_000_000_000, Land::Key);
        assert!(!e.arrived());
        frame(&e, 50_000);
        assert!(e.tick(false) && e.arrived());
        assert!(e.paused() && !e.shared.clock.lock().unwrap().running);
    }

    /// After a jump the clock waits for the picture, never longer than WAIT_AT_MOST; a pause meanwhile holds.
    #[test]
    fn the_film_goes_on_from_a_jump_with_its_picture() {
        let running = |e: &Engine| e.shared.clock.lock().unwrap().running;
        let mut e = still_engine();
        e.seek_as(10_000_000_000, Land::There);
        std::thread::sleep(Duration::from_millis(20));
        assert!(!e.tick(false) && !running(&e));
        assert_eq!(e.position(), 10_000_000_000, "it stands until its picture comes");
        frame(&e, 10_000);
        assert!(e.tick(false) && running(&e));
        e.seek_as(20_000_000_000, Land::There);
        *e.shared.waiting.lock().unwrap() = Instant::now().checked_sub(WAIT_AT_MOST);
        e.tick(false);
        assert!(running(&e), "the sound goes on without a picture that does not come");
        e.seek_as(30_000_000_000, Land::There);
        e.set_paused(true);
        frame(&e, 30_000);
        assert!(e.tick(false) && !running(&e));
        e.set_paused(false);
        assert!(running(&e));
    }

    /// A picture's memory is used again only when the window has let go of it, and never grows without end.
    #[test]
    fn a_pictures_memory_is_used_again() {
        let mut p = Paper::default();
        let a = p.take(64);
        p.keep(&a);
        let b = p.take(64);
        p.keep(&b);
        assert!(!Arc::ptr_eq(&a, &b), "the first is still shown");
        let at = a.as_ptr();
        drop(a);
        let mut c = p.take(64);
        assert!(c.as_ptr() == at && Arc::get_mut(&mut c).is_some());
        p.keep(&c);
        assert_eq!(p.take(32).len(), 32, "a window of another size");
        assert!(p.0.is_empty());
        let all: Vec<_> = (0..20)
            .map(|_| {
                let a = p.take(8);
                p.keep(&a);
                a
            })
            .collect();
        assert!(all.len() == 20 && p.0.len() == FRAMES + 3);
    }

    /// Packets that make no frame never leave more than TIMES_AT_MOST times behind.
    #[test]
    fn times_never_grow_without_bound() {
        let mut t = Times::default();
        for i in 0..100_000u64 {
            t.push(i);
        }
        assert_eq!(t.0.len(), TIMES_AT_MOST);
        assert_eq!(t.next(0), 100_000 - TIMES_AT_MOST as u64);
    }

    #[test]
    fn h264_is_read() {
        for c in ["V_MPEG4/ISO/AVC", "avc1", "avc3", "V_AV1", "V_VP9"] {
            assert!(picture_codec_read(c), "{c}");
        }
        assert!(!picture_codec_read("V_MPEGH/ISO/HEVC"));
    }

    #[test]
    fn times_as_people_read_them() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(61_500_000_000), "1:01");
        assert_eq!(clock(3_723_000_000_000), "1:02:03");
    }

    #[test]
    fn the_thai_track_is_chosen_first() {
        let t = |id, kind, lang: &str| Track { id, kind, language: lang.into(), ..Track::default() };
        let tracks = vec![t(1, Kind::Video, ""), t(2, Kind::Audio, "en"), t(3, Kind::Audio, "th"), t(4, Kind::Subtitle, "en")];
        assert_eq!(choose(&tracks, Kind::Audio, |_| true), Some(3));
        assert_eq!(choose(&tracks, Kind::Audio, |t| t.id != 3), Some(2), "Thai that cannot play is passed over");
        assert_eq!(choose(&tracks, Kind::Video, |_| true), Some(1));
        assert_eq!(choose(&tracks, Kind::Other, |_| true), None);
    }

    #[test]
    fn cues_of_the_film_are_kept_in_order_once_each() {
        let cue = |a: u64, b: u64, t: &str| Cue { start_ns: a, end_ns: b, lines: vec![t.into()], marks: Vec::new() };
        let mut v = Vec::new();
        add_cue(&mut v, cue(1_000, 2_000, "ก"));
        add_cue(&mut v, cue(5_000_000_000, 5_000_000_000, "ข"));
        add_cue(&mut v, cue(6_000_000_000, 7_000_000_000, "ค"));
        add_cue(&mut v, cue(1_000, 2_000, "ก"));
        assert_eq!(v.len(), 3, "read again after a jump back: once");
        assert_eq!(v[1].end_ns, 6_000_000_000, "no duration: until the next");
        add_cue(&mut v, cue(3_000, 4_000, "ง"));
        assert!(v.windows(2).all(|w| w[0].start_ns <= w[1].start_ns));
        for i in 0..(MOST_CUES as u64 + 10) {
            add_cue(&mut v, cue(10_000_000_000 + i, 10_000_000_001 + i, "x"));
        }
        assert_eq!(v.len(), MOST_CUES);
    }

    /// A film on this machine (PHAI_FILM) played without sound: frames come, in time, and its
    /// subtitles; `cargo test -p phai-player --release -- --ignored --nocapture a_film`.
    #[test]
    #[ignore]
    fn a_film_plays() {
        let Some(path) = std::env::var_os("PHAI_FILM") else { return };
        let t0 = Instant::now();
        let mut e = Engine::open(Path::new(&path), 0, false, (640, 360), 1.0, None).expect("opens");
        eprintln!("opened in {:?}: {} tracks, {} ns, video {:?} audio {:?} subs {:?}", t0.elapsed(), e.info.tracks.len(), e.info.duration_ns, e.info.video, e.info.audio, e.info.subs);
        let mut shown = 0;
        let mut first = None;
        while t0.elapsed() < Duration::from_secs(12) && !e.ended() {
            if e.tick(false) {
                shown += 1;
                first.get_or_insert(t0.elapsed());
            }
            for n in e.notes() {
                eprintln!("note: {n:?}");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        eprintln!("first frame after {first:?}; {shown} shown, {} dropped, at {} ns; cues now {:?}", e.dropped(), e.position(), e.cues_at(e.position()).len());
        assert!(shown > 0);
    }

    /// Where the picture's time goes: decoding and turning into pixels, a frame at a time.
    #[test]
    #[ignore]
    fn a_film_decodes_in_time() {
        let Some(path) = std::env::var_os("PHAI_FILM") else { return };
        let f = std::fs::File::open(&path).unwrap();
        let mut dm = Demuxer::open(std::io::BufReader::new(f)).unwrap();
        let v = dm.tracks().iter().find(|t| t.kind == Kind::Video).unwrap().id;
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 12);
        let mut dec = phai_video::vp9::Decoder::new();
        dec.set_threads(threads);
        let (mut td, mut tp, mut n) = (Duration::ZERO, Duration::ZERO, 0);
        let mut px = vec![0u32; 1280 * 720];
        for p in dm.by_ref().flatten().filter(|p| p.track == v).take(120) {
            let t = Instant::now();
            let frames = dec.decode(&p.data).unwrap();
            td += t.elapsed();
            for f in frames {
                let t = Instant::now();
                phai_video::picture::draw(&phai_video::picture::Planes::from(&f), &mut px, 1280, 720, 1280, threads);
                tp += t.elapsed();
                n += 1;
            }
        }
        eprintln!("{n} frames: decoding {:?} a frame, to pixels {:?} a frame ({threads} threads)", td / n.max(1), tp / n.max(1));
    }

    #[test]
    #[ignore]
    fn real_film_ac3_five_minutes() {
        let Some(path) = std::env::var_os("PHAI_AC3_FILM") else { return };
        let f = std::fs::File::open(&path).unwrap();
        let mut dm = Demuxer::open(std::io::BufReader::new(f)).unwrap();
        let ac3_track = dm.tracks().iter().find(|t| t.kind == Kind::Audio && matches!(t.codec.as_str(), "A_AC3" | "ac-3")).expect("no AC-3 track").clone();
        let dur_ns = dm.duration_ns();
        if dur_ns > 0 {
            let _ = dm.seek(dur_ns / 2, ac3_track.id);
        }
        let mut dec = phai_audio::ac3::Decoder::new(false);
        let mut frames = 0usize;
        let mut errors = 0usize;
        let mut peak = [0.0f32; 6];
        let mut sum_sq = [0.0f64; 6];
        let mut samples_per_ch = 0u64;
        // How sharply the first channel bends where two blocks meet, and everywhere else: a wrong transform cracks at the seams.
        let (mut seam, mut inside, mut last) = ((0.0f64, 0u64), (0.0f64, 0u64), [0.0f32; 2]);
        let t0 = Instant::now();
        let target_frames = 5 * 60 * 48_000 / 1536; // 9375 frames = 5 minutes at 48 kHz
        for p in dm.by_ref().flatten().filter(|p| p.track == ac3_track.id).take(target_frames) {
            match dec.decode_frame(&p.data) {
                Ok(pcm) => {
                    let ch = dec.channels.max(1) as usize;
                    let n = pcm.len() / ch;
                    for i in 0..n {
                        let v = pcm[i * ch];
                        let bend = f64::from((v - 2.0 * last[1] + last[0]).abs());
                        last = [last[1], v];
                        let at = if i % 256 < 2 { &mut seam } else { &mut inside };
                        (at.0, at.1) = (at.0 + bend, at.1 + 1);
                        for c in 0..ch.min(6) {
                            let v = pcm[i * ch + c];
                            let av = v.abs();
                            if av > peak[c] { peak[c] = av; }
                            sum_sq[c] += (v as f64) * (v as f64);
                        }
                    }
                    samples_per_ch += n as u64;
                    frames += 1;
                }
                Err(_) => errors += 1,
            }
        }
        let elapsed = t0.elapsed().as_secs_f64();
        let audio_secs = samples_per_ch as f64 / dec.rate.max(1) as f64;
        let xrt = audio_secs / elapsed.max(1e-9);
        eprintln!(
            "REAL FILM AC-3: track={} acmod={} lfe={} rate={}ch={} frames={frames} errors={errors} audio={audio_secs:.2}s elapsed={elapsed:.2}s ({xrt:.1}x RT)",
            ac3_track.id, dec.acmod, dec.lfeon, dec.rate, dec.channels
        );
        for c in 0..(dec.channels as usize).min(6) {
            let rms = (sum_sq[c] / samples_per_ch.max(1) as f64).sqrt();
            eprintln!("  ch{c}: peak={:.4} rms={:.4}", peak[c], rms);
        }
        let ratio = (seam.0 / seam.1.max(1) as f64) / (inside.0 / inside.1.max(1) as f64).max(1e-12);
        eprintln!("  damaged frames: {}; bend at the seams / elsewhere: {ratio:.3}", dec.damaged);
        assert_eq!((errors, dec.damaged), (0, 0));
        assert!(frames > 100 && (0.9..1.1).contains(&ratio));
    }

    #[test]
    fn the_clock_stops_when_paused_and_runs_at_its_speed() {
        let mut c = Clock { base: 5, at: Instant::now(), running: false, speed: 1.0 };
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(c.now(), 5);
        c.running = true;
        c.speed = 2.0;
        c.set(0);
        std::thread::sleep(Duration::from_millis(20));
        assert!(c.now() >= 38_000_000, "{}", c.now());
    }

    /// A device as PipeWire's corked stream or a paused card is with nothing free in it: a write while held waits until
    /// the sound goes on. (held, frames heard, times a write waited)
    #[derive(Clone, Default)]
    struct Corked(Arc<Mutex<(bool, u64, u64)>>);
    impl Sink for Corked {
        fn rate(&self) -> u32 {
            48_000
        }
        fn write(&mut self, frames: &[f32]) -> Result<(), String> {
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                let mut m = self.0.lock().unwrap();
                if !m.0 {
                    m.1 += (frames.len() / 2) as u64;
                    return Ok(());
                }
                m.2 += 1;
                drop(m);
                if Instant::now() > until {
                    return Err("stuck".into());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        fn pause(&mut self, held: bool) {
            self.0.lock().unwrap().0 = held;
        }
        fn flush(&mut self) {}
        fn delay(&self) -> f64 {
            0.0
        }
        fn name(&self) -> String {
            String::new()
        }
    }

    /// Held, the sound thread gives its device nothing (a write there waits for the very thread that would let it go
    /// on); a jump while held goes through; going on, the sound goes on.
    #[test]
    fn the_sound_goes_on_after_a_pause() {
        let sh = Arc::new(Shared {
            gen: AtomicU64::new(1),
            paused: AtomicBool::new(false),
            clock: Mutex::new(Clock { base: 0, at: Instant::now(), running: true, speed: 1.0 }),
            waiting: Mutex::new(None),
            sound_clock: AtomicBool::new(false),
            frames: Default::default(),
            target: Mutex::new((0, 0)),
            raw: AtomicBool::new(false),
            volume: AtomicU32::new(1f32.to_bits()),
            cues: Default::default(),
            notes: Default::default(),
            read_all: AtomicBool::new(false),
            video_done: AtomicBool::new(false),
            pace: AtomicU32::new(PACE.to_bits()),
            dropped: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        });
        // MPEG-1 Layer III, 128 kbit/s, 48 kHz, stereo: silent frames of 384 bytes, 24 ms each
        let mut mp3 = vec![0u8; 384];
        mp3[..4].copy_from_slice(&[0xFF, 0xFB, 0x94, 0x00]);
        let track = Track { id: 1, kind: Kind::Audio, codec: "A_MPEG/L3".into(), private: vec![], language: String::new(), width: 0, height: 0, rate: 48_000, channels: 2 };
        let packet = |gen: u64, i: u64| Item::Packet(gen, Packet { track: 1, pts_ns: i * 24_000_000, data: mp3.clone(), duration_ns: None, keyframe: true, offset: 0 });
        let dev = Corked::default();
        let (tx, rx) = mpsc::sync_channel::<Item>(AUDIO_DEPTH);
        let (s2, d2) = (sh.clone(), dev.clone());
        let t = std::thread::spawn(move || sound_thread(s2, rx, Some(track), Box::new(move |_, _| Ok(Box::new(d2.clone()))), String::new()));
        let heard = || dev.0.lock().unwrap().1;
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let until = Instant::now() + Duration::from_secs(3);
            while !ok() {
                assert!(Instant::now() < until, "{what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        (0..10).for_each(|i| tx.send(packet(1, i)).unwrap());
        wait("it plays", &|| heard() >= 9 * 1152);
        // held, with more of the film coming
        sh.paused.store(true, Ordering::Relaxed);
        wait("the device is held", &|| dev.0.lock().unwrap().0);
        (10..20).for_each(|i| tx.send(packet(1, i)).unwrap());
        std::thread::sleep(Duration::from_millis(150));
        let before = heard();
        assert_eq!(dev.0.lock().unwrap().2, 0, "a held device was written to");
        sh.paused.store(false, Ordering::Relaxed);
        wait("the sound goes on after the pause", &|| heard() >= before + 9 * 1152);
        // held, and a jump
        sh.paused.store(true, Ordering::Relaxed);
        wait("held again", &|| dev.0.lock().unwrap().0);
        (20..30).for_each(|i| tx.send(packet(1, i)).unwrap());
        sh.gen.store(2, Ordering::SeqCst);
        tx.send(Item::Flush(2, 0)).unwrap();
        (0..10).for_each(|i| tx.send(packet(2, i)).unwrap());
        std::thread::sleep(Duration::from_millis(150));
        let before = heard();
        sh.paused.store(false, Ordering::Relaxed);
        wait("the sound goes on after a jump while held", &|| heard() >= before + 9 * 1152);
        std::thread::sleep(Duration::from_millis(100));
        assert!(heard() <= before + 10 * 1152, "nothing of before the jump");
        // the film closed while held: the thread ends
        sh.paused.store(true, Ordering::Relaxed);
        tx.send(packet(2, 10)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        sh.stop.store(true, Ordering::Relaxed);
        wait("it ends", &|| t.is_finished());
    }
}
