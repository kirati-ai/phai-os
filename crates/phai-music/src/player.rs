//! The player: two threads beside the window, so the window never waits for sound and sound
//! never waits for the window.
//!
//! The decoding thread takes the window's orders (play this file from this time, jump, stop),
//! reads the whole file into memory first (so a song deleted or a USB drive pulled out while it
//! plays plays on to its end), decodes it block by block, makes it stereo and as loud as
//! ReplayGain says, and hands the blocks to the sound thread through a channel that holds at most
//! [`DEPTH`] blocks (about three quarters of a second): it never runs far ahead, and memory stays
//! the same however long the song. The sound thread applies the volume, changes the rate when the
//! card cannot play the song's own, and writes to the sink, which waits as the device plays; it
//! knows where the song is from what it wrote less what the device has not played yet.
//!
//! Every song played, and every jump, has a new generation number: blocks of an older one still
//! in the channel are thrown away, and the device's buffer flushed, so a jump is heard at once.
//! Pause is a flag the sound thread reads; while held it takes nothing, the decoding thread waits
//! (still answering orders), and the device is corked.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use phai_audio::stream::Decoder;

use crate::mix;
use crate::output::Sink;
use crate::tags::{self, Format};

/// How many blocks wait between the two threads.
pub const DEPTH: usize = 8;
/// The largest file played (read into memory whole).
pub const MOST_BYTES: u64 = 1 << 30;
/// Blocks that fail one after another before a song is given up.
const MOST_BAD: usize = 64;
/// The device is let go after this long with nothing to play (other programs may want it).
const IDLE: Duration = Duration::from_secs(10);

/// What opens a sink at a rate for a song (the real one: output::open with the settings).
pub type Opener = Box<dyn FnMut(u32, &str) -> Result<Box<dyn Sink>, String> + Send>;

/// What the window asks.
#[derive(Debug, Clone)]
enum Order {
    Play { id: u64, path: PathBuf, at: f64, gain: f32 },
    Seek(f64),
    Stop,
    Quit,
}

/// What the player tells the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Song `id` is playing: its length, its rate and channels, and where its sound goes.
    Started { id: u64, seconds: f64, rate: u32, channels: u32 },
    /// Song `id` played to its end.
    Ended { id: u64 },
    /// Song `id` cannot be played: why, in Thai.
    Failed { id: u64, why: String },
    /// The sound cannot go out (no device, the device busy): why, in Thai. Song `id` stops.
    NoSound { id: u64, why: String },
    /// Where the sound goes now ("PipeWire", "การ์ดเสียง ...").
    Device(String),
    /// Blocks of song `id` that could not be decoded were skipped (a damaged part).
    Skipped { id: u64, blocks: usize },
}

/// A block of sound for the sound thread.
enum Block {
    /// A new generation begins: song `id` at `rate`, from `at` seconds.
    Begin { gen: u64, id: u64, rate: u32, at: f64, name: String },
    /// Stereo frames at the generation's rate.
    Sound { gen: u64, frames: Vec<f32> },
    /// The generation's song has no more sound.
    End { gen: u64, id: u64 },
    /// Nothing more for now: stop and let what is held go.
    Hush { gen: u64 },
}

/// What both threads and the window share.
struct Shared {
    gen: AtomicU64,
    held: AtomicBool,
    /// The volume as f32 bits (already curved, 0 to 1).
    volume: AtomicU32,
    /// Where the song is, seconds as f64 bits, and the id it belongs to.
    at: AtomicU64,
    at_id: AtomicU64,
    /// A generation the sound thread could not play (the decoding thread stops it).
    dead: AtomicU64,
    /// The window is closing: both threads end (a paused sound thread does not wait on blocks).
    quit: AtomicBool,
}

pub struct Player {
    orders: Sender<Order>,
    shared: Arc<Shared>,
    pub events: Receiver<Event>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Player {
    pub fn start(open: Opener) -> Player {
        let (otx, orx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let (btx, brx) = mpsc::sync_channel(DEPTH);
        let shared = Arc::new(Shared { gen: AtomicU64::new(0), held: AtomicBool::new(false), volume: AtomicU32::new(1f32.to_bits()), at: AtomicU64::new(0), at_id: AtomicU64::new(0), dead: AtomicU64::new(0), quit: AtomicBool::new(false) });
        let (s1, s2) = (shared.clone(), shared.clone());
        let e2 = etx.clone();
        let t1 = std::thread::Builder::new().name("phai-music decode".into()).spawn(move || decoding(orx, btx, etx, s1)).expect("a thread");
        let t2 = std::thread::Builder::new().name("phai-music sound".into()).spawn(move || sounding(brx, e2, s2, open)).expect("a thread");
        Player { orders: otx, shared, events: erx, threads: vec![t1, t2] }
    }

    /// Song `id` at `path` played from `at` seconds, `gain` times as loud (ReplayGain); `held`:
    /// made ready but paused (the last song on opening the window).
    pub fn play(&self, id: u64, path: &Path, at: f64, gain: f32, held: bool) {
        self.shared.held.store(held, Ordering::SeqCst);
        let _ = self.orders.send(Order::Play { id, path: path.to_path_buf(), at, gain });
    }

    pub fn seek(&self, at: f64) {
        let _ = self.orders.send(Order::Seek(at.max(0.0)));
    }

    pub fn stop(&self) {
        let _ = self.orders.send(Order::Stop);
    }

    pub fn pause(&self, held: bool) {
        self.shared.held.store(held, Ordering::SeqCst);
    }

    /// The volume, already as loud as it sounds (mix::volume).
    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::SeqCst);
    }

    /// Where song `id` is (seconds), if it is the one the sound thread has.
    pub fn position(&self, id: u64) -> Option<f64> {
        (self.shared.at_id.load(Ordering::SeqCst) == id).then(|| f64::from_bits(self.shared.at.load(Ordering::SeqCst)))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::SeqCst);
        let _ = self.orders.send(Order::Quit);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// The song at `path` read and opened for decoding.
fn open_song(path: &Path) -> Result<Decoder, String> {
    let len = std::fs::metadata(path).map_err(|e| tags::open_words(&e))?.len();
    if len > MOST_BYTES {
        return Err("ไฟล์ใหญ่เกินไป (เกิน 1 GB)".into());
    }
    let data: Arc<[u8]> = std::fs::read(path).map_err(|e| tags::open_words(&e))?.into();
    if phai_audio::stream::kind(&data).is_none() {
        let f = Format::of_name(path).unwrap_or_default();
        return Err(match f {
            // an MP4 whose movie is not there: a download or a recording not finished
            Format::M4a => format!("ไฟล์ {} นี้ไม่สมบูรณ์ หรือเสียหาย", f.name()),
            _ => "ไฟล์นี้ไม่ใช่เสียงที่เล่นได้ หรือเสียหาย".into(),
        });
    }
    Decoder::open(data).map_err(|e| match e {
        // a file of a kind read here holding a sound that is not (ALAC in an M4A...): not damaged
        phai_audio::Error::Unsupported(w) => format!("ยังเล่นเสียงในไฟล์นี้ไม่ได้ ({w})"),
        e => format!("ไฟล์เสียหาย: {e}"),
    })
}

/// The decoding thread.
fn decoding(orders: Receiver<Order>, blocks: SyncSender<Block>, events: Sender<Event>, sh: Arc<Shared>) {
    struct Now {
        id: u64,
        dec: Decoder,
        gen: u64,
        gain: f32,
        bad: usize,
        skipped: usize,
        /// Decoded to its end (kept: a jump back may still come while the last blocks play).
        done: bool,
    }
    let mut now: Option<Now> = None;
    // a block made and not yet taken (the channel was full)
    let mut waiting: Option<Block> = None;
    loop {
        // the block made before handed over; an order waited for when there is nothing to do (or
        // no room for the block), else only looked at
        let order = if let Some(b) = waiting.take() {
            match blocks.try_send(b) {
                Ok(()) => orders.try_recv().ok(),
                Err(TrySendError::Full(b)) => {
                    waiting = Some(b);
                    match orders.recv_timeout(Duration::from_millis(15)) {
                        Ok(o) => Some(o),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                Err(TrySendError::Disconnected(_)) => return,
            }
        } else if now.as_ref().is_none_or(|n| n.done) {
            match orders.recv() {
                Ok(o) => Some(o),
                Err(_) => return,
            }
        } else {
            orders.try_recv().ok()
        };
        if let Some(o) = order {
            match o {
                Order::Quit => return,
                Order::Stop => {
                    now = None;
                    let gen = sh.gen.fetch_add(1, Ordering::SeqCst) + 1;
                    waiting = Some(Block::Hush { gen });
                }
                Order::Play { id, path, at, gain } => {
                    let gen = sh.gen.fetch_add(1, Ordering::SeqCst) + 1;
                    match open_song(&path) {
                        Ok(mut dec) => {
                            let at = if at > 0.0 && dec.total > 0 { dec.seek((at * dec.rate as f64) as u64) as f64 / dec.rate as f64 } else { 0.0 };
                            let _ = events.send(Event::Started { id, seconds: dec.seconds(), rate: dec.rate, channels: dec.channels });
                            let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            waiting = Some(Block::Begin { gen, id, rate: dec.rate, at, name });
                            now = Some(Now { id, dec, gen, gain, bad: 0, skipped: 0, done: false });
                        }
                        Err(why) => {
                            now = None;
                            waiting = Some(Block::Hush { gen });
                            let _ = events.send(Event::Failed { id, why });
                        }
                    }
                }
                Order::Seek(at) => {
                    if let Some(n) = &mut now {
                        let gen = sh.gen.fetch_add(1, Ordering::SeqCst) + 1;
                        let frame = (at * n.dec.rate as f64) as u64;
                        let frame = if n.dec.total > 0 { frame.min(n.dec.total) } else { frame };
                        let placed = n.dec.seek(frame) as f64 / n.dec.rate as f64;
                        n.gen = gen;
                        n.done = false;
                        n.bad = 0;
                        waiting = Some(Block::Begin { gen, id: n.id, rate: n.dec.rate, at: placed, name: String::new() });
                    }
                }
            }
            continue;
        }
        // the sound thread could not play this generation: stopped
        if let Some(n) = &now {
            if sh.dead.load(Ordering::SeqCst) == n.gen {
                now = None;
                continue;
            }
        }
        if waiting.is_some() {
            continue;
        }
        let Some(n) = &mut now else { continue };
        if n.done {
            continue;
        }
        match n.dec.next() {
            Some(Ok(block)) => {
                n.bad = 0;
                let mut st = mix::stereo(&block, n.dec.channels as usize);
                if n.gain != 1.0 {
                    st.iter_mut().for_each(|s| *s *= n.gain);
                }
                waiting = Some(Block::Sound { gen: n.gen, frames: st });
            }
            Some(Err(_)) => {
                n.bad += 1;
                n.skipped += 1;
                if n.bad >= MOST_BAD {
                    let _ = events.send(Event::Failed { id: n.id, why: "ไฟล์เสียหายมากจนเล่นต่อไม่ได้".into() });
                    let gen = n.gen;
                    waiting = Some(Block::End { gen, id: n.id });
                    n.done = true;
                }
            }
            None => {
                if n.skipped > 0 {
                    let _ = events.send(Event::Skipped { id: n.id, blocks: n.skipped });
                }
                waiting = Some(Block::End { gen: n.gen, id: n.id });
                n.done = true;
                n.skipped = 0;
            }
        }
    }
}

/// The sound thread.
fn sounding(blocks: Receiver<Block>, events: Sender<Event>, sh: Arc<Shared>, mut open: Opener) {
    let mut sink: Option<Box<dyn Sink>> = None;
    let mut sink_rate = 0u32;
    let mut device = String::new();
    // the generation playing, its song, its rate, where it began, frames written since
    let mut gen = 0u64;
    let mut id = 0u64;
    let mut rate = 44_100u32;
    let mut began = 0.0f64;
    let mut written = 0u64;
    let mut resample = mix::Rate::new(rate, rate);
    let mut held = false;
    let mut idle_since = Some(Instant::now());
    while !sh.quit.load(Ordering::SeqCst) {
        // pause: the device corked, nothing taken
        let want_held = sh.held.load(Ordering::SeqCst);
        if want_held != held {
            held = want_held;
            if let Some(s) = &mut sink {
                s.pause(held);
            }
        }
        if held {
            std::thread::sleep(Duration::from_millis(15));
            // a newer generation (a jump or another song) still goes through while paused
            if sh.gen.load(Ordering::SeqCst) == gen {
                continue;
            }
        }
        let b = match blocks.recv_timeout(Duration::from_millis(50)) {
            Ok(b) => b,
            Err(RecvTimeoutError::Timeout) => {
                // nothing for a while: the device let go
                if let (Some(t), true) = (idle_since, sink.is_some()) {
                    if t.elapsed() > IDLE {
                        sink = None;
                        sink_rate = 0;
                    }
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match b {
            Block::Begin { gen: g, id: i, rate: r, at, name } => {
                if g < sh.gen.load(Ordering::SeqCst) {
                    continue;
                }
                gen = g;
                id = i;
                began = at;
                written = 0;
                idle_since = None;
                sh.at_id.store(id, Ordering::SeqCst);
                sh.at.store(at.to_bits(), Ordering::SeqCst);
                // the stream made again for another rate; else what it holds thrown away
                if sink.is_none() || r != rate {
                    sink = None;
                    match open(r, &name) {
                        Ok(s) => {
                            sink_rate = s.rate();
                            if s.name() != device {
                                device = s.name();
                                let _ = events.send(Event::Device(device.clone()));
                            }
                            sink = Some(s);
                        }
                        Err(why) => {
                            sh.dead.store(g, Ordering::SeqCst);
                            let _ = events.send(Event::NoSound { id, why });
                            continue;
                        }
                    }
                } else if let Some(s) = &mut sink {
                    s.flush();
                }
                rate = r;
                resample = mix::Rate::new(rate, sink_rate.max(1));
                if let Some(s) = &mut sink {
                    s.pause(held);
                }
            }
            Block::Sound { gen: g, frames } => {
                if g != gen || g < sh.gen.load(Ordering::SeqCst) || sink.is_none() {
                    continue;
                }
                let v = f32::from_bits(sh.volume.load(Ordering::SeqCst));
                let out: Vec<f32> = resample.run(&frames).into_iter().map(|s| s * v).collect();
                let Some(s) = &mut sink else { continue };
                if let Err(why) = s.write(&out) {
                    // the device went away (unplugged, PipeWire restarted): open again once
                    sink = None;
                    match open(rate, "") {
                        Ok(mut s2) => {
                            sink_rate = s2.rate();
                            resample = mix::Rate::new(rate, sink_rate.max(1));
                            let _ = s2.write(&resample.run(&frames));
                            sink = Some(s2);
                        }
                        Err(_) => {
                            sh.dead.store(g, Ordering::SeqCst);
                            let _ = events.send(Event::NoSound { id, why });
                            continue;
                        }
                    }
                }
                written += (frames.len() / 2) as u64;
                let lag = sink.as_ref().map_or(0.0, |s| s.delay());
                let at = (began + written as f64 / rate as f64 - lag).max(began);
                sh.at.store(at.to_bits(), Ordering::SeqCst);
            }
            Block::End { gen: g, id: i } => {
                if g != gen {
                    continue;
                }
                // what the device holds played out (at most a second waited, a pause waits on)
                let until = Instant::now() + Duration::from_secs(1);
                while let Some(s) = &sink {
                    if s.delay() <= 0.005 || Instant::now() > until || sh.gen.load(Ordering::SeqCst) != g {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                if sh.gen.load(Ordering::SeqCst) == g {
                    let _ = events.send(Event::Ended { id: i });
                }
                idle_since = Some(Instant::now());
            }
            Block::Hush { gen: g } => {
                gen = g;
                if let Some(s) = &mut sink {
                    s.flush();
                }
                idle_since = Some(Instant::now());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A sink in a test: keeps what it is given, plays at once (or never: `stuck`).
    struct Fake {
        rate: u32,
        got: Arc<Mutex<Vec<f32>>>,
        flushes: Arc<AtomicU64>,
    }

    impl Sink for Fake {
        fn rate(&self) -> u32 {
            self.rate
        }
        fn write(&mut self, f: &[f32]) -> Result<(), String> {
            self.got.lock().unwrap().extend_from_slice(f);
            Ok(())
        }
        fn pause(&mut self, _: bool) {}
        fn flush(&mut self) {
            self.flushes.fetch_add(1, Ordering::SeqCst);
        }
        fn delay(&self) -> f64 {
            0.0
        }
        fn name(&self) -> String {
            "ทดสอบ".into()
        }
    }

    fn wait_for(p: &Player, want: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut seen = Vec::new();
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            if let Ok(e) = p.events.recv_timeout(Duration::from_millis(50)) {
                let done = want(&e);
                seen.push(e);
                if done {
                    return seen;
                }
            }
        }
        panic!("not seen; seen {seen:?}");
    }

    fn song(dir: &Path, name: &str, seconds: u32) -> PathBuf {
        let s = crate::demo::Song { title: "ก", artist: "ข", album: "ค", year: "", track: 1, genre: "", seconds, tone: 440.0 };
        let p = dir.join(name);
        std::fs::write(&p, crate::demo::flac(&s, None, 8_000)).unwrap();
        p
    }

    /// A song played to its end: every frame reaches the sink, at the volume set; a song deleted
    /// as it starts plays on; a damaged file and a missing one are said, in Thai; a jump is heard.
    #[test]
    fn songs_played() {
        let dir = std::env::temp_dir().join(format!("phai-music-play-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = song(&dir, "a.flac", 3);
        let got = Arc::new(Mutex::new(Vec::new()));
        let flushes = Arc::new(AtomicU64::new(0));
        let (g2, f2) = (got.clone(), flushes.clone());
        let p = Player::start(Box::new(move |rate, _| Ok(Box::new(Fake { rate, got: g2.clone(), flushes: f2.clone() }) as Box<dyn Sink>)));
        p.set_volume(0.5);
        p.play(1, &a, 0.0, 1.0, false);
        // deleted as it plays (once it has started, read whole): it is in memory
        let mut seen = wait_for(&p, |e| matches!(e, Event::Started { id: 1, .. }));
        let _ = std::fs::remove_file(&a);
        seen.extend(wait_for(&p, |e| matches!(e, Event::Ended { id: 1 })));
        assert!(seen.iter().any(|e| matches!(e, Event::Started { id: 1, rate: 8_000, channels: 2, .. })), "{seen:?}");
        assert!(seen.contains(&Event::Device("ทดสอบ".into())));
        {
            let g = got.lock().unwrap();
            assert_eq!(g.len(), 2 * 8_000 * 3, "every frame");
            let loud = g.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(loud > 0.05 && loud <= 0.5 + 1e-3, "the volume: {loud}");
        }
        assert!((p.position(1).unwrap() - 3.0).abs() < 0.01);
        // a missing file, a damaged MP3 (a tag and one frame's header, no frame)
        p.play(2, &dir.join("gone.flac"), 0.0, 1.0, false);
        assert!(matches!(&wait_for(&p, |e| matches!(e, Event::Failed { .. }))[..], [.., Event::Failed { id: 2, why }] if why.contains("ไม่พบไฟล์")));
        std::fs::write(dir.join("x.mp3"), b"ID3\x03\0\0\0\0\0\0\xFF\xFB\x90\x44").unwrap();
        p.play(3, &dir.join("x.mp3"), 0.0, 1.0, false);
        assert!(matches!(&wait_for(&p, |e| matches!(e, Event::Failed { .. }))[..], [.., Event::Failed { id: 3, why }] if why.contains("MP3")));
        // from the middle: two seconds of three left
        got.lock().unwrap().clear();
        let b = song(&dir, "b.flac", 3);
        p.play(4, &b, 1.0, 1.0, false);
        wait_for(&p, |e| matches!(e, Event::Ended { id: 4 }));
        let n = got.lock().unwrap().len() / 2;
        assert!((n as i64 - 16_000).abs() <= 4096, "{n}");
        // ReplayGain's factor applied
        got.lock().unwrap().clear();
        p.play(5, &b, 0.0, 0.0, false);
        wait_for(&p, |e| matches!(e, Event::Ended { id: 5 }));
        assert!(got.lock().unwrap().iter().all(|v| *v == 0.0));
        drop(p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No device: said, and the song stops (no hang); the next song tries again.
    #[test]
    fn no_device() {
        let dir = std::env::temp_dir().join(format!("phai-music-nodev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = song(&dir, "a.flac", 2);
        let tries = Arc::new(AtomicU64::new(0));
        let t2 = tries.clone();
        let p = Player::start(Box::new(move |_, _| {
            t2.fetch_add(1, Ordering::SeqCst);
            Err("การ์ดเสียงถูกโปรแกรมอื่นใช้อยู่".into())
        }));
        p.play(1, &a, 0.0, 1.0, false);
        let seen = wait_for(&p, |e| matches!(e, Event::NoSound { .. }));
        assert!(matches!(seen.last(), Some(Event::NoSound { id: 1, why }) if why.contains("ใช้อยู่")));
        p.play(2, &a, 0.0, 1.0, false);
        wait_for(&p, |e| matches!(e, Event::NoSound { id: 2, .. }));
        assert_eq!(tries.load(Ordering::SeqCst), 2);
        // pausing, stopping and quitting never wait on it
        p.pause(true);
        p.stop();
        drop(p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Paused: nothing taken; a jump while paused is flushed and goes on from there once played.
    #[test]
    fn paused_and_jumped() {
        let dir = std::env::temp_dir().join(format!("phai-music-pause-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = song(&dir, "a.flac", 4);
        let got = Arc::new(Mutex::new(Vec::new()));
        let flushes = Arc::new(AtomicU64::new(0));
        let (g2, f2) = (got.clone(), flushes.clone());
        let p = Player::start(Box::new(move |rate, _| Ok(Box::new(Fake { rate, got: g2.clone(), flushes: f2.clone() }) as Box<dyn Sink>)));
        p.play(1, &a, 0.0, 1.0, true);
        wait_for(&p, |e| matches!(e, Event::Started { id: 1, .. }));
        std::thread::sleep(Duration::from_millis(200));
        assert!(got.lock().unwrap().is_empty(), "held: nothing played");
        p.seek(3.0);
        std::thread::sleep(Duration::from_millis(100));
        p.pause(false);
        wait_for(&p, |e| matches!(e, Event::Ended { id: 1 }));
        let n = got.lock().unwrap().len() / 2;
        assert!(n <= 8_000 + 4096, "from the third second: {n}");
        assert!(flushes.load(Ordering::SeqCst) >= 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
