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

/// A frame ready to show: its time and its pixels (R G B A) at the size it was made for.
#[derive(Clone)]
pub struct Shown {
    pub gen: u64,
    pub pts: u64,
    pub w: usize,
    pub h: usize,
    pub rgba: Arc<[u8]>,
}

/// What the threads share with the window.
struct Shared {
    gen: AtomicU64,
    paused: AtomicBool,
    clock: Mutex<Clock>,
    /// The sound thread keeps the clock (it has a device and a track that plays).
    sound_clock: AtomicBool,
    frames: Mutex<std::collections::VecDeque<Shown>>,
    /// The size (device pixels) frames are made at; (0, 0): their own.
    target: Mutex<(usize, usize)>,
    /// The volume as it is heard (mix::volume), as f32 bits.
    volume: AtomicU32,
    cues: Mutex<Vec<Cue>>,
    /// What the reader and decoders have to say: why a track cannot play, the end.
    notes: Mutex<Vec<Note>>,
    /// The reader has given all; the picture thread has decoded all it was given.
    read_all: AtomicBool,
    video_done: AtomicBool,
    /// Frames dropped as too late (for the file's info).
    dropped: AtomicU64,
    stop: AtomicBool,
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
    Seek(u64),
    Audio(Option<u32>),
    Subs(Option<u32>),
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
}

/// The tracks people choose among, of `kind`.
pub fn tracks_of(info: &Info, kind: Kind) -> Vec<&Track> {
    info.tracks.iter().filter(|t| t.kind == kind).collect()
}

/// Whether the picture codec `codec` is read here: VP9 and AV1, both Phai's own (phai-video).
pub fn picture_codec_read(codec: &str) -> bool {
    matches!(codec, "V_VP9" | "vp09" | "VP90") || is_av1(codec) || is_h264(codec)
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
        let shared = Arc::new(Shared {
            gen: AtomicU64::new(1),
            paused: AtomicBool::new(paused),
            clock: Mutex::new(Clock { base: at_ns, at: Instant::now(), running: !paused, speed: 1.0 }),
            sound_clock: AtomicBool::new(false),
            frames: Mutex::new(Default::default()),
            target: Mutex::new(target),
            volume: AtomicU32::new(volume.to_bits()),
            cues: Mutex::new(Vec::new()),
            notes: Mutex::new(Vec::new()),
            read_all: AtomicBool::new(false),
            video_done: AtomicBool::new(video.is_none()),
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
        Ok(Engine { shared, orders, info, shown: None, ended: false, traced: None })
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
        let mut c = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner());
        let now = c.now();
        c.running = !p;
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

    /// The volume as heard (mix::volume of the slider and mute).
    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.to_bits(), Ordering::Relaxed);
    }

    /// Jumps to `ns` (within the film).
    pub fn seek(&mut self, ns: u64) {
        let ns = if self.info.duration_ns > 0 { ns.min(self.info.duration_ns.saturating_sub(1)) } else { ns };
        self.shared.gen.fetch_add(1, Ordering::SeqCst);
        self.shared.frames.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.shared.read_all.store(false, Ordering::Relaxed);
        self.shared.video_done.store(self.info.video.is_none() || self.picture_note().is_some(), Ordering::Relaxed);
        self.shared.sound_clock.store(false, Ordering::Relaxed);
        self.shared.clock.lock().unwrap_or_else(|e| e.into_inner()).set(ns);
        self.ended = false;
        let _ = self.orders.send(Order::Seek(ns));
    }

    fn picture_note(&self) -> Option<String> {
        self.shared.notes.lock().unwrap_or_else(|e| e.into_inner()).iter().find_map(|n| if let Note::NoPicture(w) = n { Some(w.clone()) } else { None })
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
            "phai-player: at {} ms of {} (sound clock {}), {} frames ready, shown {:?}, read all {}, pictures done {}, dropped {}, gen {}",
            self.shared.clock.lock().unwrap_or_else(|e| e.into_inner()).now() / 1_000_000,
            self.info.duration_ns / 1_000_000,
            sh.sound_clock.load(Ordering::Relaxed),
            sh.frames.lock().unwrap_or_else(|e| e.into_inner()).len(),
            self.shown.as_ref().map(|f| f.pts / 1_000_000),
            sh.read_all.load(Ordering::Relaxed),
            sh.video_done.load(Ordering::Relaxed),
            sh.dropped.load(Ordering::Relaxed),
            sh.gen.load(Ordering::SeqCst),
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
    let mut seek_to = Some(start).filter(|&s| s > 0);
    let mut at_end = false;
    let mut errors = 0;
    loop {
        if sh.stop.load(Ordering::Relaxed) {
            return;
        }
        // orders: the last jump wins
        loop {
            match orders.try_recv() {
                Ok(Order::Seek(ns)) => seek_to = Some(ns),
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
        if let Some(ns) = seek_to.take() {
            gen = sh.gen.load(Ordering::SeqCst);
            let key = video.or(audio).unwrap_or(0);
            let landed = dm.seek(ns, key).unwrap_or(0);
            let _ = landed;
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

/// A picture that cannot keep up still moves: a late frame is made into pixels when none has been
/// for this long (so the screen shows where the film is, a frame now and then, while it catches up).
const STILL_AT_MOST: Duration = Duration::from_millis(300);

/// Decoding and turning into pixels, timed: `phai-player --bench FILM WxH` (on the machine itself).
pub fn bench(path: &Path, w: usize, h: usize) -> Result<String, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut dm = Demuxer::open(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
    let t = dm.tracks().iter().find(|t| t.kind == Kind::Video).ok_or("no picture")?.clone();
    if !picture_codec_read(&t.codec) {
        return Err(format!("{} is not read yet", codec_name(&t.codec)));
    }
    let v = t.id;
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 12);
    let mut dec = Pictures::new(&t.codec, &t.private, threads);
    let (mut td, mut tp, mut n) = (Duration::ZERO, Duration::ZERO, 0u32);
    let mut px = vec![0u32; w * h];
    let all = Instant::now();
    for p in dm.by_ref().flatten().filter(|p| p.track == v).take(150) {
        let t = Instant::now();
        let frames = dec.decode(&p.data).map_err(|e| e.to_string())?;
        td += t.elapsed();
        for f in frames {
            let t = Instant::now();
            phai_video::picture::draw(&phai_video::picture::Planes::from(&f), &mut px, w, h, w, threads);
            tp += t.elapsed();
            n += 1;
        }
    }
    for f in dec.flush() {
        let t = Instant::now();
        phai_video::picture::draw(&phai_video::picture::Planes::from(&f), &mut px, w, h, w, threads);
        tp += t.elapsed();
        n += 1;
    }
    Ok(format!("{n} frames in {:?}: decoding {:?} a frame, to {w} x {h} pixels {:?} a frame, on {threads} threads", all.elapsed(), td / n.max(1), tp / n.max(1)))
}

/// RGBA bytes from 0xAARRGGBB pixels.
fn to_rgba(px: &[u32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(px.len() * 4);
    for &p in px {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]);
    }
}

fn picture_thread(sh: Arc<Shared>, rx: Receiver<Item>, track: &Track, colour: phai_video::demux::Colour, display: Option<(u32, u32)>) {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 12);
    // the tile columns and the loop filter on threads (VP9 1080p: 16 -> 41-63 frames a second)
    let mut dec = Pictures::new(&track.codec, &track.private, threads);
    let mut gen = 0u64;
    let mut not_before = 0u64;
    let mut px: Vec<u32> = Vec::new();
    // when a frame was last made into pixels
    let mut made = Instant::now();
    // packet times waiting for their frames (H.264: frames come out in presentation order)
    let mut times = Times::default();
    while let Ok(item) = rx.recv() {
        if sh.stop.load(Ordering::Relaxed) {
            return;
        }
        match item {
            Item::Flush(g, ns) => {
                gen = g;
                not_before = ns;
                dec = Pictures::new(&track.codec, &track.private, threads);
                times = Times::default();
                sh.video_done.store(false, Ordering::Relaxed);
            }
            Item::End(g) => {
                if g == gen || gen == 0 {
                    // the pictures still held for output order are the film's last frames
                    let mut last = 0;
                    for f in dec.flush() {
                        last = times.next(last);
                        let mut v = View { sh: &sh, g, not_before, made: &mut made, px: &mut px, colour: &colour, display, threads };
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
                let reorders = dec.reorders();
                if reorders {
                    times.push(p.pts_ns);
                }
                let Ok(frames) = dec.decode(&p.data) else { continue };
                for f in frames {
                    let pts = if reorders { times.next(p.pts_ns) } else { p.pts_ns };
                    let mut v = View { sh: &sh, g, not_before, made: &mut made, px: &mut px, colour: &colour, display, threads };
                    if !v.show(&f, pts) {
                        return;
                    }
                }
            }
        }
    }
}

/// What the picture thread needs to turn one decoded frame into a shown one.
struct View<'a> {
    sh: &'a Shared,
    g: u64,
    not_before: u64,
    made: &'a mut Instant,
    px: &'a mut Vec<u32>,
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
        if !sh.paused.load(Ordering::Relaxed) && pts + LATE < now && self.made.elapsed() < STILL_AT_MOST {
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
        self.px.resize(w * h, 0);
        phai_video::picture::draw(&planes, self.px, w, h, w, self.threads);
        let mut rgba = Vec::new();
        to_rgba(self.px, &mut rgba);
        let shown = Shown { gen: self.g, pts, w, h, rgba: rgba.into() };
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
        // held: nothing written (the write would wait for this very thread to let the device go on);
        // a jump still goes through, as the packets of before it are of another generation
        if paused && matches!(&item, Some(Item::Packet(g, _)) if *g == sh.gen.load(Ordering::SeqCst)) {
            kept = item;
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        // the clock, from the device (while it plays at the film's own speed)
        if let Some(s) = &sink {
            let speed = sh.clock.lock().unwrap_or_else(|e| e.into_inner()).speed;
            if !paused && (speed - 1.0).abs() < 1e-6 && gen == sh.gen.load(Ordering::SeqCst) && written_end > 0 {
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
                let v = f32::from_bits(sh.volume.load(Ordering::Relaxed));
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
            sound_clock: AtomicBool::new(false),
            frames: Default::default(),
            target: Mutex::new((0, 0)),
            volume: AtomicU32::new(1f32.to_bits()),
            cues: Default::default(),
            notes: Default::default(),
            read_all: AtomicBool::new(false),
            video_done: AtomicBool::new(false),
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
