//! Player: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in player_ui.rs, which Phai Studio writes from player.phf.
//!
//! วิดีโอไผ่'s window: a film opened (from the command line, the menu, a file dropped on it)
//! plays in the middle; the bar at the foot shows where it is and is the way to jump; the menus
//! hold the rest, each with its key, as Windows' players have them. It remembers, per film, where
//! it was left off (up to [`MOST_RESUME`] films) and opens there; the volume and the subtitles'
//! size are kept for next time (~/.config/phai/video.conf). Subtitles: the film's own tracks, or
//! a file beside it (Thai first: name.th.srt...), or one opened; drawn white with a dark edge over
//! the foot of the picture, their size and timing changed from the menu.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::engine::{self, clock, Engine, Land, Note};
use crate::player_ui::{clicked, PlayerEvents, FORM};
use phai_ui::drawn::{Key, Order, Pointer, Program};
use phai_surface::{Control, Dialog, Form, Live, Menu, MenuItem, Painter, Rect};
use phai_video::subtitle::{self, Cue};
use phai_sound::mix::MOST;
use phai_video::Kind;

/// Films whose place is remembered at most.
pub const MOST_RESUME: usize = 200;
/// The bars hide after this long without the pointer moving, in full screen.
const BARS_FOR: Duration = Duration::from_secs(3);

/// The volume of the slider's place (0 to 1): its middle is the film as it is, its end twice that. It stays at 100 % a little to
/// each side, or nobody would find it again.
fn slid_to(place: f32) -> f32 {
    let v = place * MOST;
    if (v - 1.0).abs() < 0.04 { 1.0 } else { v }
}

/// Whether the pointer, not moved for `still`, has rested in full screen (a slider being dragged is held, not resting).
fn rests(full: bool, still: Duration, held: bool) -> bool {
    full && !held && still > BARS_FOR
}
/// What is said by the menu bar goes after this long.
const SAID_FOR: Duration = Duration::from_secs(8);

/// Where the subtitles come from now.
#[derive(Debug, Clone, PartialEq)]
pub enum Subs {
    Off,
    /// One of the film's tracks.
    Track(u32),
    /// A file (beside the film or opened): its cues.
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub volume: f32,
    pub muted: bool,
    /// Subtitle letters' height, in the form's units.
    pub subs_size: f32,
    /// Where each film was left off (path, ns), the latest first.
    pub resume: Vec<(PathBuf, u64)>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { volume: 0.8, muted: false, subs_size: 26.0, resume: Vec::new() }
    }
}

fn config_dir(home: &Path) -> PathBuf {
    home.join(".config").join("phai")
}

impl Settings {
    pub fn load(home: &Path) -> Settings {
        let mut s = Settings::default();
        let dir = config_dir(home);
        if let Ok(t) = std::fs::read_to_string(dir.join("video.conf")) {
            for line in t.lines() {
                let Some((k, v)) = line.split_once('=') else { continue };
                match (k.trim(), v.trim()) {
                    ("volume", v) => s.volume = v.parse::<f32>().ok().filter(|v| v.is_finite()).unwrap_or(0.8).clamp(0.0, MOST),
                    ("muted", v) => s.muted = v == "1",
                    ("subs_size", v) => s.subs_size = v.parse::<f32>().unwrap_or(26.0).clamp(12.0, 72.0),
                    _ => {}
                }
            }
        }
        if let Ok(t) = std::fs::read_to_string(dir.join("video-resume.tsv")) {
            for line in t.lines().take(MOST_RESUME) {
                if let Some((p, ns)) = line.rsplit_once('\t') {
                    if let Ok(ns) = ns.parse() {
                        s.resume.push((PathBuf::from(p), ns));
                    }
                }
            }
        }
        s
    }

    pub fn save(&self, home: &Path) {
        let dir = config_dir(home);
        let _ = std::fs::create_dir_all(&dir);
        let conf = format!("volume={}\nmuted={}\nsubs_size={}\n", self.volume, self.muted as u8, self.subs_size);
        let _ = std::fs::write(dir.join("video.conf"), conf);
        let mut t = String::new();
        for (p, ns) in self.resume.iter().take(MOST_RESUME) {
            // a path with a tab or a new line in it is not kept (it could not be read back)
            let p = p.to_string_lossy();
            if !p.contains(['\t', '\n', '\r']) {
                t.push_str(&format!("{p}\t{ns}\n"));
            }
        }
        let tmp = dir.join("video-resume.tsv.new");
        if std::fs::write(&tmp, t).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("video-resume.tsv"));
        }
    }

    /// Where `path` was left off (none near its start or its end).
    pub fn resume_at(&self, path: &Path) -> u64 {
        self.resume.iter().find(|(p, _)| p == path).map(|(_, ns)| *ns).unwrap_or(0)
    }

    /// `path` left off at `ns` of `len` (forgotten when near the start or played to the end). A film opens at its start, so
    /// one only looked into again (its first five minutes) keeps the place it had.
    pub fn remember(&mut self, path: &Path, ns: u64, len: u64) {
        if ns < 300_000_000_000 && self.resume_at(path) > ns {
            return;
        }
        self.resume.retain(|(p, _)| p != path);
        let near_end = len > 0 && ns + 30_000_000_000 > len;
        if ns > 10_000_000_000 && !near_end {
            self.resume.insert(0, (path.to_path_buf(), ns));
        }
        self.resume.truncate(MOST_RESUME);
    }
}

pub struct Player {
    live: Live,
    pub home: PathBuf,
    pub settings: Settings,
    pub engine: Option<Engine>,
    /// No sound device (pictures, tests).
    pub still: bool,
    /// Why the film cannot be opened, or what it is doing, shown in the middle.
    pub note: Option<String>,
    /// Cues of a subtitle file.
    file_cues: subtitle::Subtitles,
    pub subs: Subs,
    /// Subtitles moved later (+) or sooner (-), ns.
    subs_shift: i64,
    /// The window as last drawn.
    area: Rect,
    held: Option<&'static str>,
    full: bool,
    moved_at: Instant,
    /// The last press on the picture: a second one soon after, near it, is a double click.
    pressed: Option<(i32, i32, Instant)>,
    /// When the words by the time were said: they go after [`SAID_FOR`].
    said: Option<Instant>,
    /// Where the film playing had been left when it was opened from its start: gone to when asked, however long since.
    left: u64,
    bars_always: bool,
    /// The film is the desktop's to show, over the black drawn here.
    by_desktop: bool,
    /// How the picture fills the screen: fitted, filled (cut), or at an aspect asked.
    pub aspect: Option<f32>,
    fill: bool,
    order: Option<Order>,
    /// Asked to pick a film, or subtitles.
    picking_subs: bool,
    step: bool,
    saved_at: Instant,
    repeat: bool,
    /// The film's slider is held: whether the film was playing, and the place still to be shown.
    scrub: Option<(bool, Option<u64>)>,
    /// The system was told to keep the screen on.
    watched: bool,
    /// On the person's bus: the keyboard's keys for films come by it, whatever window is in front.
    keys: phai_dbus::media::Player,
}

/// What a film's file name says without its folder and kind (the window's title).
pub fn film_name(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The picture of a film `fw` x `fh` (display size) in `screen`: fitted (letterboxed), filled
/// (cut to fill), or at an aspect asked.
pub fn place(fw: u32, fh: u32, screen: Rect, aspect: Option<f32>, fill: bool) -> Rect {
    if fw == 0 || fh == 0 || screen.w <= 0 || screen.h <= 0 {
        return screen;
    }
    let ar = aspect.unwrap_or(fw as f32 / fh as f32);
    let (mut w, mut h) = (screen.w as f32, screen.w as f32 / ar);
    if (h > screen.h as f32) != fill {
        h = screen.h as f32;
        w = h * ar;
    }
    let (w, h) = (w.round().max(1.0) as i32, h.round().max(1.0) as i32);
    Rect::new(screen.x + (screen.w - w) / 2, screen.y + (screen.h - h) / 2, w, h)
}

impl Player {
    pub fn open(home: PathBuf) -> Player {
        let settings = Settings::load(&home);
        let mut p = Player {
            live: Live { css: crate::player_ui::sheet(), ..Live::default() },
            home,
            settings,
            engine: None,
            still: false,
            note: None,
            file_cues: subtitle::Subtitles::new(Vec::new()),
            subs: Subs::Off,
            subs_shift: 0,
            area: Rect::new(0, 0, FORM.size[0], FORM.size[1]),
            held: None,
            full: false,
            moved_at: Instant::now(),
            pressed: None,
            said: None,
            left: 0,
            bars_always: false,
            by_desktop: false,
            aspect: None,
            fill: false,
            order: None,
            picking_subs: false,
            step: false,
            saved_at: Instant::now(),
            repeat: false,
            scrub: None,
            watched: false,
            keys: phai_dbus::media::Player::start("phaiplayer", "วิดีโอไผ่ · Phai Video"),
        };
        for (id, says) in [
            ("back", "ย้อนหลัง 10 วินาที (ลูกศรซ้าย)"),
            ("play", "เล่น (Space)"),
            ("pause", "หยุดชั่วคราว (Space)"),
            ("ahead", "ข้ามไป 10 วินาที (ลูกศรขวา)"),
            ("subs", "คำบรรยายถัดไป (S)"),
            ("mute", "ปิดเสียง (M)"),
            ("muted", "เปิดเสียง (M)"),
            ("volume", "ความดัง (100% คือเสียงเดิมของหนัง หมุนล้อเมาส์ก็ได้)"),
            ("full", "เต็มจอ (F11 หรือดับเบิลคลิกที่ภาพ)"),
            ("unfull", "ออกจากเต็มจอ (Esc หรือดับเบิลคลิกที่ภาพ)"),
        ] {
            p.live.set_tooltip(id, says);
        }
        p.show();
        p
    }

    fn volume_heard(&self) -> f32 {
        phai_sound::mix::loud(self.settings.volume, self.settings.muted)
    }

    /// Opens and plays `path` from its start (the owner, 2026-12-28: a film opened again does not stay where it was last);
    /// going on from there is the menu's.
    pub fn play_file(&mut self, path: &Path) {
        self.play_from(path, 0);
    }

    fn play_from(&mut self, path: &Path, at: u64) {
        self.keep_place();
        self.engine = None;
        self.scrub = None;
        self.file_cues = subtitle::Subtitles::new(Vec::new());
        self.subs = Subs::Off;
        self.subs_shift = 0;
        self.note = Some(format!("กำลังเปิด {}…", film_name(path)));
        let left = self.settings.resume_at(path);
        self.left = if at == 0 { left } else { 0 };
        let target = self.target_px(None);
        let opener: Option<engine::Opener> = if self.still {
            None
        } else {
            Some(Box::new(|rate, song: &str| phai_sound::open(phai_sound::Out::Auto, rate, song)))
        };
        match Engine::open(path, at, false, target, self.volume_heard(), opener) {
            Ok(e) => {
                self.note = None;
                // the film's own Thai subtitles were chosen by the engine; else a file beside it
                if let Some(id) = e.info.subs {
                    self.subs = Subs::Track(id);
                } else if let Some(f) = subtitle::find_beside(path).into_iter().next() {
                    self.load_subs(&f);
                }
                self.engine = Some(e);
                if at > 0 {
                    self.say(format!("เล่นต่อจาก {}", clock(at)));
                } else if left > 0 {
                    self.say(format!("ค้างไว้ที่ {}", clock(left)));
                }
            }
            Err(why) => self.note = Some(why),
        }
        self.show();
    }

    fn load_subs(&mut self, f: &Path) {
        match std::fs::read(f) {
            Ok(b) => {
                let cues = subtitle::Subtitles::from_file(&b);
                if cues.is_empty() {
                    self.say(format!("ไม่พบคำบรรยายใน {}", f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                } else {
                    self.file_cues = cues;
                    self.subs = Subs::File(f.to_path_buf());
                    if let Some(e) = &mut self.engine {
                        if e.info.subs.is_some() {
                            e.set_subs(None);
                        }
                    }
                }
            }
            Err(e) => self.say(format!("เปิดไฟล์คำบรรยายไม่ได้: {e}")),
        }
    }

    /// Words by the menu bar, for a while; all of them in the tip when the room is too small.
    fn say(&mut self, words: String) {
        self.live.set_tooltip("status", words.clone());
        self.live.text.insert("status".into(), words);
        self.said = Some(Instant::now());
    }

    /// Where the film is kept, for next time.
    fn keep_place(&mut self) {
        if let Some(e) = &self.engine {
            let (p, at, len) = (e.info.path.clone(), e.position(), e.info.duration_ns);
            self.settings.remember(&p, at, len);
            if !self.still {
                self.settings.save(&self.home);
            }
        }
        self.saved_at = Instant::now();
    }

    /// The screen's rectangle in the form (all the window in full screen with the bars hidden).
    fn screen(&self) -> Rect {
        if self.bars_hidden() {
            return self.area;
        }
        FORM.rect_live(self.area, &self.live, "screen").unwrap_or(self.area)
    }

    fn bars_hidden(&self) -> bool {
        !self.bars_always && self.pointer_rests()
    }

    /// The pointer has rested in full screen: it is not shown over the film until it moves (also while the bars are
    /// kept always shown).
    fn pointer_rests(&self) -> bool {
        rests(self.full, self.moved_at.elapsed(), self.held.is_some())
    }

    /// The picture's place in units, and its size in the screen's pixels.
    fn picture_place(&self, film: Option<(u32, u32)>) -> (Rect, usize, usize) {
        let k = phai_ui::drawn::scale().max(0.5);
        let (fw, fh) = film.unwrap_or((16, 9));
        let r = place(fw, fh, self.screen(), self.aspect, self.fill);
        (r, (r.w as f32 * k).round() as usize, (r.h as f32 * k).round() as usize)
    }

    fn target_px(&self, film: Option<(u32, u32)>) -> (usize, usize) {
        let (_, w, h) = self.picture_place(film);
        (w, h)
    }

    fn film_size(&self) -> Option<(u32, u32)> {
        self.engine.as_ref()?.info.film_size()
    }

    /// How the film stands told to whoever asks on the person's bus, and what the keyboard's keys asked of it done.
    fn media_keys(&mut self) -> bool {
        use phai_dbus::media::{Press, State, Status};
        let mut any = false;
        while let Some(p) = self.keys.asked() {
            any = true;
            match p {
                Press::PlayPause | Press::Play | Press::Pause => self.play_pause(),
                Press::Stop => self.stop_film(),
                // a film stands alone: back and on in it, as the buttons beside play do
                Press::Next => self.jump(10),
                Press::Previous => self.jump(-10),
            }
        }
        let status = match (&self.engine, self.playing()) {
            (None, _) => Status::Stopped,
            (_, true) => Status::Playing,
            _ => Status::Paused,
        };
        let title = self.engine.as_ref().and_then(|e| std::path::Path::new(&e.info.path).file_stem().map(|s| s.to_string_lossy().into_owned())).unwrap_or_default();
        self.keys.tell(State { status, title, next: self.engine.is_some(), previous: self.engine.is_some(), ..State::default() });
        any
    }

    /// Whether the film plays; while its slider is held, whether it will.
    fn playing(&self) -> bool {
        match (&self.scrub, &self.engine) {
            (Some((was, _)), Some(_)) => *was,
            (_, e) => e.as_ref().is_some_and(|e| !e.paused()),
        }
    }

    /// The film's slider at `at`: its picture is shown while it is held, the next place asked for only when the last
    /// has come (a decoder is never given more than one jump at a time); let go, the film goes on from there.
    fn scrub_to(&mut self, at: u64, done: bool) {
        let Some(e) = &mut self.engine else {
            self.scrub = None;
            return;
        };
        let was = self.scrub.map_or(!e.paused(), |s| s.0);
        if done {
            self.scrub = None;
            e.seek_as(at, Land::Key);
            e.set_paused(!was);
            return;
        }
        if !e.paused() {
            e.set_paused(true);
        }
        let ready = e.arrived();
        if ready {
            e.seek_as(at, Land::Key);
        }
        self.scrub = Some((was, (!ready).then_some(at)));
    }

    /// The form's words and what shows, from the state.
    pub fn show(&mut self) {
        let playing = self.playing();
        let has = self.engine.is_some();
        let mut hidden: Vec<&str> = Vec::new();
        hidden.push(if playing { "play" } else { "pause" });
        hidden.push(if self.settings.muted { "mute" } else { "muted" });
        hidden.push(if self.full { "full" } else { "unfull" });
        if has || self.note.is_some() {
            hidden.extend(["welcome", "welcome_title", "welcome_note", "open"]);
        }
        if self.bars_hidden() {
            hidden.extend(["menubar", "seek", "time_at", "time_len", "back", "play", "pause", "ahead", "status", "speed", "subs", "mute", "muted", "volume", "volume_at", "full", "unfull"]);
        }
        self.live.hidden = hidden.into_iter().map(String::from).collect();
        for id in ["seek", "back", "ahead", "play", "pause", "subs"] {
            if has {
                self.live.off.remove(id);
            } else {
                self.live.off.insert(id.into());
            }
        }
        self.live.value.insert("volume".into(), self.settings.volume / MOST);
        self.live.text.insert("volume_at".into(), if self.settings.muted { "ปิด".into() } else { format!("{}%", percent(self.settings.volume)) });
        let speed = self.engine.as_ref().map(|e| e.speed()).unwrap_or(1.0);
        self.live.text.insert("speed".into(), if (speed - 1.0).abs() < 1e-6 { String::new() } else { format!("ความเร็ว {speed:.2}x") });
        self.times();
    }

    fn times(&mut self) {
        let (at, len) = self.engine.as_ref().map(|e| (e.position(), e.info.duration_ns)).unwrap_or((0, 0));
        self.live.text.insert("time_at".into(), clock(at));
        self.live.text.insert("time_len".into(), if len > 0 { format!("/ {}", clock(len)) } else { String::new() });
        if self.held != Some("seek") {
            self.live.value.insert("seek".into(), if len > 0 { (at as f64 / len as f64).clamp(0.0, 1.0) as f32 } else { 0.0 });
        }
    }

    pub fn play_pause(&mut self) {
        if let Some(e) = &mut self.engine {
            let p = !e.paused();
            e.set_paused(p);
            if p {
                self.keep_place();
            }
        }
        self.show();
    }

    pub fn stop_film(&mut self) {
        self.keep_place();
        self.engine = None;
        self.scrub = None;
        self.file_cues = subtitle::Subtitles::new(Vec::new());
        self.note = None;
        self.live.text.insert("status".into(), String::new());
        self.show();
    }

    pub fn jump(&mut self, by_s: i64) {
        if let Some(e) = &mut self.engine {
            let here = e.position();
            let at = (here as i64 + by_s * 1_000_000_000).max(0) as u64;
            e.seek_as(at, Land::From(here));
        }
        self.times();
    }

    pub fn seek_to(&mut self, ns: u64) {
        if let Some(e) = &mut self.engine {
            e.seek(ns);
        }
        self.times();
    }

    fn set_volume(&mut self, v: f32) {
        self.settings.volume = v.clamp(0.0, MOST);
        if self.settings.volume > 0.0 {
            self.settings.muted = false;
        }
        let heard = self.volume_heard();
        if let Some(e) = &self.engine {
            e.set_volume(heard);
        }
        self.say(format!("ความดัง {}%", percent(self.settings.volume)));
        self.show();
    }

    fn menu_now(&self) -> MenuNow {
        MenuNow { film: self.engine.is_some(), playing: self.playing(), full: self.full, muted: self.settings.muted, fill: self.fill, aspect: self.aspect, repeat: self.repeat, left: self.left, volume: self.settings.volume }
    }

    fn toggle_mute(&mut self) {
        self.settings.muted = !self.settings.muted;
        let heard = self.volume_heard();
        if let Some(e) = &self.engine {
            e.set_volume(heard);
        }
        self.show();
    }

    pub fn toggle_full(&mut self) {
        self.full = !self.full;
        self.moved_at = Instant::now();
        self.order = Some(Order::Fullscreen);
        self.show();
    }

    /// The next sound track (round, then back to the first).
    fn audio_next(&mut self) {
        let Some(e) = &mut self.engine else { return };
        let ids: Vec<u32> = engine::tracks_of(&e.info, Kind::Audio).iter().map(|t| t.id).collect();
        if ids.len() < 2 {
            self.say("ไฟล์นี้มีเสียงช่องเดียว".into());
            return;
        }
        let i = e.info.audio.and_then(|a| ids.iter().position(|x| *x == a)).map(|i| (i + 1) % ids.len()).unwrap_or(0);
        e.set_audio(Some(ids[i]));
        let t = e.info.tracks.iter().find(|t| t.id == ids[i]).cloned().unwrap_or_default();
        self.say(format!("เสียง: {}", track_words(&t)));
    }

    /// The next subtitles: off, the film's tracks, the files beside it.
    fn subs_next(&mut self) {
        let Some(e) = &self.engine else { return };
        let mut ways = vec![Subs::Off];
        ways.extend(engine::tracks_of(&e.info, Kind::Subtitle).iter().map(|t| Subs::Track(t.id)));
        ways.extend(subtitle::find_beside(&e.info.path).into_iter().map(Subs::File));
        if let Subs::File(f) = &self.subs {
            if !ways.contains(&self.subs) {
                ways.push(Subs::File(f.clone()));
            }
        }
        let i = ways.iter().position(|w| *w == self.subs).map(|i| (i + 1) % ways.len()).unwrap_or(0);
        self.choose_subs(ways[i].clone());
    }

    fn choose_subs(&mut self, s: Subs) {
        let words = match &s {
            Subs::Off => "ปิดคำบรรยาย".to_string(),
            Subs::Track(id) => {
                let t = self.engine.as_ref().and_then(|e| e.info.tracks.iter().find(|t| t.id == *id).cloned()).unwrap_or_default();
                format!("คำบรรยาย: {}", track_words(&t))
            }
            Subs::File(f) => format!("คำบรรยาย: {}", f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        };
        match &s {
            Subs::File(f) => {
                let f = f.clone();
                self.load_subs(&f);
            }
            Subs::Track(id) => {
                self.file_cues = subtitle::Subtitles::new(Vec::new());
                if let Some(e) = &mut self.engine {
                    e.set_subs(Some(*id));
                }
                self.subs = s;
            }
            Subs::Off => {
                self.file_cues = subtitle::Subtitles::new(Vec::new());
                if let Some(e) = &mut self.engine {
                    if e.info.subs.is_some() {
                        e.set_subs(None);
                    }
                }
                self.subs = s;
            }
        }
        self.say(words);
    }

    /// The cues to show now.
    fn cues_now(&self) -> Vec<Cue> {
        let Some(e) = &self.engine else { return Vec::new() };
        let at = (e.position() as i64 - self.subs_shift).max(0) as u64;
        match &self.subs {
            Subs::Off => Vec::new(),
            Subs::Track(_) => e.cues_at(at),
            Subs::File(_) => self.file_cues.at(at).into_iter().cloned().collect(),
        }
    }

    fn info_dialog(&mut self) {
        let Some(e) = &self.engine else { return };
        let mut t = format!("{}\n{} · ยาว {}\n", e.info.path.display(), e.info.format, clock(e.info.duration_ns));
        for tr in &e.info.tracks {
            let what = match tr.kind {
                Kind::Video => format!("ภาพ: {} {} x {}", engine::codec_name(&tr.codec), tr.width, tr.height),
                Kind::Audio => format!("เสียง: {}", track_words(tr)),
                Kind::Subtitle => format!("คำบรรยาย: {}", track_words(tr)),
                Kind::Other => continue,
            };
            t.push_str(&what);
            t.push('\n');
        }
        t.push_str(&format!("ภาพที่ข้ามไปเพราะช้าไม่ทัน: {}", e.dropped()));
        self.live.dialog = Some(Dialog::alert("ข้อมูลไฟล์", &t, "ตกลง"));
    }
}

/// Whether `p` is a subtitle file by its kind (.srt, .ass, .ssa, .vtt, .sub).
pub fn is_subtitle_file(p: &Path) -> bool {
    p.extension().map(|x| x.to_string_lossy().to_lowercase()).is_some_and(|x| matches!(x.as_str(), "srt" | "ass" | "ssa" | "vtt" | "sub"))
}

/// A track for people: its codec, language, rate and channels.
pub fn track_words(t: &phai_video::Track) -> String {
    let mut w = engine::codec_name(&t.codec).to_string();
    let lang = match t.language.as_str() {
        "th" | "tha" => "ไทย",
        "en" | "eng" => "อังกฤษ",
        "ja" | "jpn" => "ญี่ปุ่น",
        "ko" | "kor" => "เกาหลี",
        "zh" | "chi" | "zho" => "จีน",
        "" | "und" => "",
        other => other,
    };
    if !lang.is_empty() {
        w = format!("{lang} · {w}");
    }
    if t.kind == Kind::Audio && t.rate > 0 {
        w.push_str(&format!(" · {} kHz · {} ช่อง", t.rate / 1000, t.channels));
    }
    w
}

/// The left button, as evdev numbers it.
const LEFT_BUTTON: u32 = 0x110;

/// What the picture's own menu goes by.
#[derive(Clone, Copy, Default)]
struct MenuNow {
    film: bool,
    playing: bool,
    full: bool,
    muted: bool,
    fill: bool,
    aspect: Option<f32>,
    repeat: bool,
    left: u64,
    volume: f32,
}

/// The loudness a row of the menu sets (`loud_150`: one and a half times the film's own).
fn loudness(id: &str) -> Option<f32> {
    id.strip_prefix("loud_")?.parse::<u8>().ok().map(|p| (p as f32 / 100.0).min(MOST))
}

/// The loudness in a hundredth's steps, as people are told it.
fn percent(v: f32) -> u32 {
    (v * 100.0).round() as u32
}

impl MenuNow {
    /// A row of the menu bar's: its words stay, only marked when it is what is in force.
    fn marked(&self, r: MenuItem) -> MenuItem {
        let checked = self.row(r.clone()).checked;
        MenuItem { checked, ..r }
    }

    /// The rows of a menu as they stand now, those of a group (`in_audio`: the menu `audio`) beside its row.
    fn rows(&self, rows: Vec<MenuItem>) -> Vec<MenuItem> {
        let group = |r: &MenuItem| r.id.strip_prefix("in_").and_then(|n| crate::player_ui::menu_named(n, false));
        rows.into_iter()
            .filter(|r| r.id != "recent" || self.left > 0)
            .map(|r| match group(&r) {
                Some(more) => r.sub(more.into_iter().map(|m| self.row(m)).collect()),
                None => self.row(r),
            })
            .collect()
    }

    /// A row of the menu: what it would do now, the picture's shape in force marked, what needs a film off without one.
    fn row(&self, mut r: MenuItem) -> MenuItem {
        let mut say = |words: &str, icon: &str| (r.words, r.icon) = (words.into(), icon.into());
        match r.id.as_str() {
            "play_pause" if self.playing => say("หยุดชั่วคราว", "pause"),
            "fullscreen_menu" if self.full => say("ออกจากเต็มจอ", "fullscreen-exit"),
            "recent" => say(&format!("ดูต่อจาก {}", clock(self.left)), "clock"),
            "mute_menu" if self.muted => say("เปิดเสียง", "sound"),
            _ => {}
        }
        let is = |a: f32| self.aspect.is_some_and(|b| (a - b).abs() < 1e-6);
        r.checked = match r.id.as_str() {
            "fit_window" => self.aspect.is_none() && !self.fill,
            "fill_window" => self.fill,
            "aspect_16_9" => is(16.0 / 9.0),
            "aspect_4_3" => is(4.0 / 3.0),
            "repeat_menu" => self.repeat,
            id => !self.muted && loudness(id).is_some_and(|v| percent(v) == percent(self.volume)),
        };
        r.off = !self.film && !matches!(r.id.as_str(), "" | "open_file" | "fullscreen_menu" | "mute_menu" | "volume_down" | "volume_up" | "repeat_menu" | "quit") && loudness(&r.id).is_none();
        r
    }
}

/// Whether a press at `at` (`None`: not on the picture) is the second of a double click; the third begins anew.
fn again(last: &mut Option<(i32, i32, Instant)>, at: Option<(i32, i32)>, now: Instant) -> bool {
    let was = last.take();
    let Some((x, y)) = at else { return false };
    if was.is_some_and(|(a, b, t)| (a - x).abs() <= 6 && (b - y).abs() <= 6 && now.saturating_duration_since(t) <= phai_ui::sys::double_click_time()) {
        return true;
    }
    *last = Some((x, y, now));
    false
}

impl PlayerEvents for Player {
    fn open_file(&mut self, _sender: &Control) {
        self.picking_subs = false;
        self.order = Some(Order::PickFiles { many: false });
    }

    fn back(&mut self, _sender: &Control) {
        self.jump(-10);
    }

    fn play(&mut self, _sender: &Control) {
        self.play_pause();
    }

    fn ahead(&mut self, _sender: &Control) {
        self.jump(10);
    }

    fn subs(&mut self, _sender: &Control) {
        self.subs_next();
    }

    fn mute(&mut self, _sender: &Control) {
        self.toggle_mute();
    }

    fn full(&mut self, _sender: &Control) {
        self.toggle_full();
    }
}

impl Program for Player {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
    }

    fn title(&self) -> Option<String> {
        self.engine.as_ref().map(|e| format!("{} · วิดีโอไผ่", film_name(&e.info.path)))
    }

    /// A menu of the menu bar, with what is in force now marked.
    fn menu_named(&self, name: &str) -> Option<Vec<phai_surface::MenuItem>> {
        let now = self.menu_now();
        Some(crate::player_ui::menu_named(name, false)?.into_iter().map(|r| now.marked(r)).collect())
    }

    /// The right button on the picture: what is done most, as it stands now.
    fn context(&mut self, on: Option<&str>, x: i32, y: i32) -> bool {
        // on none: the bars are away and the picture is all of the window
        if !matches!(on, None | Some("screen")) {
            return false;
        }
        let Some(rows) = crate::player_ui::menu_named("picture", false) else { return false };
        self.live.menu = Some(Menu::new(self.menu_now().rows(rows), x, y));
        true
    }

    fn menu(&mut self, id: &str) {
        match id {
            "open_file" => {
                self.picking_subs = false;
                self.order = Some(Order::PickFiles { many: false });
            }
            "open_subs" | "open_subs2" => {
                self.picking_subs = true;
                self.order = Some(Order::PickFiles { many: false });
            }
            "recent" => {
                // the film playing first, else the one seen last
                self.keep_place();
                let playing = self.engine.as_ref().map(|e| e.info.path.clone()).filter(|p| self.settings.resume_at(p) > 0);
                if let (Some(e), 1..) = (&mut self.engine, self.left) {
                    e.seek_as(self.left, Land::Key);
                    self.say(format!("เล่นต่อจาก {}", clock(self.left)));
                } else if let Some(p) = playing.or_else(|| self.settings.resume.first().map(|r| r.0.clone())) {
                    let at = self.settings.resume_at(&p);
                    self.play_from(&p, at);
                } else {
                    self.say("ยังไม่มีไฟล์ที่ดูค้างไว้".into());
                }
            }
            "info" => self.info_dialog(),
            "about" => {
                // the licence and the signature from the one place every Phai program reads (phai_ui::license)
                let msg = format!(
                    "วิดีโอไผ่ · Phai Video\nเครื่องเล่นวิดีโอของ Phai Desktop\nอ่านไฟล์ MKV, WebM, MP4 และ IVF ด้วยโค้ดของไผ่เอง\nภาพ: VP9 · เสียง: Opus, AAC, Vorbis, MP3, FLAC\nคำบรรยาย: SRT, ASS, WebVTT (ไทยมาก่อน)\n{}\n{}",
                    phai_ui::license::of(env!("CARGO_PKG_LICENSE")).name,
                    phai_ui::license::COPYRIGHT
                );
                self.live.dialog = Some(Dialog::alert("เกี่ยวกับวิดีโอไผ่", &msg, "ตกลง"));
            }
            "quit" => {
                self.keep_place();
                self.order = Some(Order::Close);
            }
            "play_pause" => self.play_pause(),
            "stop_menu" => self.stop_film(),
            "back_10" => self.jump(-10),
            "ahead_10" => self.jump(10),
            "back_60" => self.jump(-60),
            "ahead_60" => self.jump(60),
            "frame_step" => {
                if let Some(e) = &mut self.engine {
                    if !e.paused() {
                        e.set_paused(true);
                    }
                }
                self.step = true;
                self.show();
            }
            "speed_slower" | "speed_faster" | "speed_normal" => {
                if let Some(e) = &mut self.engine {
                    const STEPS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
                    let now = e.speed();
                    let i = STEPS.iter().position(|s| (s - now).abs() < 1e-6).unwrap_or(3);
                    let to = match id {
                        "speed_slower" => STEPS[i.saturating_sub(1)],
                        "speed_faster" => STEPS[(i + 1).min(STEPS.len() - 1)],
                        _ => 1.0,
                    };
                    e.set_speed(to);
                    if (to - 1.0).abs() > 1e-6 {
                        self.say("ความเร็วอื่นนอกจากปกติยังไม่มีเสียง".into());
                    } else {
                        // the sound comes back from where the picture is
                        let at = e.position();
                        e.seek(at);
                    }
                }
                self.show();
            }
            "repeat_menu" => {
                self.repeat = !self.repeat;
                self.say(if self.repeat { "เล่นซ้ำเมื่อจบ".into() } else { "ไม่เล่นซ้ำ".into() });
            }
            "mute_menu" => self.toggle_mute(),
            "volume_down" => self.set_volume(self.settings.volume - 0.05),
            "volume_up" => self.set_volume(self.settings.volume + 0.05),
            loud if loudness(loud).is_some() => self.set_volume(loudness(loud).unwrap_or(1.0)),
            "audio_next" => self.audio_next(),
            "subs_next" => self.subs_next(),
            "subs_off" => self.choose_subs(Subs::Off),
            "subs_bigger" | "subs_smaller" => {
                let d = if id == "subs_bigger" { 2.0 } else { -2.0 };
                self.settings.subs_size = (self.settings.subs_size + d).clamp(12.0, 72.0);
                self.say(format!("ขนาดคำบรรยาย {}", self.settings.subs_size));
            }
            "subs_later" | "subs_sooner" => {
                self.subs_shift += if id == "subs_later" { 100_000_000 } else { -100_000_000 };
                self.say(format!("คำบรรยายเลื่อน {:+.1} วินาที", self.subs_shift as f64 / 1e9));
            }
            "fullscreen_menu" => self.toggle_full(),
            "fit_window" => {
                self.aspect = None;
                self.fill = false;
            }
            "fill_window" => self.fill = true,
            "aspect_16_9" => self.aspect = Some(16.0 / 9.0),
            "aspect_4_3" => self.aspect = Some(4.0 / 3.0),
            "show_bar" => {
                self.bars_always = !self.bars_always;
                self.show();
            }
            _ => {}
        }
    }

    fn key(&mut self, k: Key) {
        match k {
            Key::Char(' ') => self.play_pause(),
            Key::Left => self.jump(-10),
            Key::Right => self.jump(10),
            Key::Up => self.jump(60),
            Key::Down => self.jump(-60),
            Key::F(11) | Key::Char('f') | Key::Char('ด') => self.toggle_full(),
            Key::Escape if self.full => self.toggle_full(),
            Key::Char('m') | Key::Char('ท') => self.toggle_mute(),
            Key::Char('s') | Key::Char('ห') => self.subs_next(),
            Key::Char('a') | Key::Char('ฟ') => self.audio_next(),
            Key::Char('.') => self.menu("frame_step"),
            Key::Char('[') => self.menu("speed_slower"),
            Key::Char(']') => self.menu("speed_faster"),
            _ => {}
        }
    }

    fn takes_files(&self) -> bool {
        true
    }

    fn files_dropped(&mut self, _x: i32, _y: i32, files: Vec<PathBuf>) -> bool {
        let Some(f) = files.into_iter().next() else { return false };
        if is_subtitle_file(&f) {
            self.load_subs(&f);
        } else {
            self.play_file(&f);
        }
        true
    }

    fn files_chosen(&mut self, paths: Vec<PathBuf>) {
        let Some(f) = paths.into_iter().next() else { return };
        if self.picking_subs || is_subtitle_file(&f) {
            self.load_subs(&f);
        } else {
            self.play_file(&f);
        }
    }

    fn order(&mut self) -> Option<Order> {
        self.order.take()
    }

    fn full_screen(&mut self, on: bool) {
        self.full = on;
        self.moved_at = Instant::now();
        self.pressed = None;
        self.show();
    }

    fn full_row(&self) -> Option<&str> {
        (self.full && !self.bars_hidden()).then_some("menubar")
    }

    fn cursor(&self, _x: i32, _y: i32) -> Option<phai_surface::Cursor> {
        self.pointer_rests().then_some(phai_surface::Cursor::None)
    }

    fn pointer(&mut self, p: Pointer) -> bool {
        let hidden_before = self.bars_hidden();
        self.moved_at = Instant::now();
        let mut changed = hidden_before;
        match p {
            Pointer::Down(x, y, button) => {
                if let Some((c, v)) = FORM.slide(self.area, &mut self.live, x, y, None) {
                    let id = c.id;
                    self.held = Some(id);
                    self.slid(id, v, false);
                    return true;
                }
                // a double click on the picture: full screen and back (as Windows' players)
                let on_it = button == LEFT_BUTTON && self.engine.is_some() && self.screen().contains(x, y) && FORM.hit_any(self.area, &self.live, x, y).is_none_or(|c| c.id == "screen");
                if again(&mut self.pressed, on_it.then_some((x, y)), Instant::now()) {
                    self.toggle_full();
                    return true;
                }
            }
            Pointer::Move(x, y) => {
                if let Some(id) = self.held {
                    if let Some((_, v)) = FORM.slide(self.area, &mut self.live, x, y, Some(id)) {
                        self.slid(id, v, false);
                        changed = true;
                    }
                }
            }
            Pointer::Up(x, y, _) => {
                if let Some(id) = self.held.take() {
                    let v = FORM.slide(self.area, &mut self.live, x, y, Some(id)).map(|(_, v)| v).unwrap_or(0.0);
                    self.slid(id, v, true);
                    changed = true;
                }
            }
            Pointer::Wheel(x, y, _, dy) => {
                // the wheel turns the volume, over the picture and the bar
                let _ = (x, y);
                self.set_volume(self.settings.volume - dy.signum() * 0.05);
                return true;
            }
        }
        if changed {
            self.show();
        }
        changed
    }

    /// The film for the desktop to show, when nothing of the player's lies over it: no menu, no word, no subtitle, and all of it in
    /// the window.
    fn film(&mut self, area: Rect, under: bool) -> Option<phai_ui::drawn::film::Film> {
        self.area = area;
        let (place, _, _) = self.picture_place(self.film_size());
        let s = self.screen();
        let inside = place.x >= s.x && place.y >= s.y && place.right() <= s.right() && place.bottom() <= s.bottom();
        let free = !under && inside && self.note.is_none() && self.cues_now().is_empty();
        let film = self.engine.as_ref().and_then(|e| {
            e.set_raw(free);
            let f = e.shown.as_ref().filter(|f| f.raw && free)?;
            Some(phai_ui::drawn::film::Film { w: f.w, h: f.h, bytes: f.px.clone(), number: f.number, place })
        });
        self.by_desktop = film.is_some();
        film
    }

    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        self.area = area;
        let screen = self.screen();
        // the welcome card is the form's own, under this: black only with a film or a word
        if self.engine.is_none() && self.note.is_none() {
            return;
        }
        p.fill(screen, 0xFF00_0000);
        let film = self.film_size();
        let (dest, w, h) = self.picture_place(film);
        if let Some(e) = &mut self.engine {
            e.set_target(w, h);
            if let Some(f) = e.shown.as_mut().filter(|_| !self.by_desktop) {
                f.drawn(w, h);
                // made at the screen's pixels for this place: copied straight in; made for
                // another size (the window just changed): scaled into it until the next frame
                p.image(&f.px, f.w, f.h, dest);
            }
        }
        // what it is doing, or why not, in the middle
        if let Some(n) = self.note.clone() {
            let tw = p.width(&n, 16.0, false);
            p.text(&n, 16.0, screen.x + ((screen.w as f32 - tw) / 2.0) as i32, screen.y + screen.h / 2, (230, 230, 230), false);
        }
        // subtitles: white with a dark edge, over the foot of the picture
        let cues = self.cues_now();
        let size = self.settings.subs_size * (dest.h as f32 / 480.0).clamp(0.7, 1.6);
        let lines: Vec<String> = cues.iter().flat_map(|c| c.lines.iter().cloned()).collect();
        let n = lines.len() as i32;
        for (i, line) in lines.iter().enumerate() {
            let tw = p.width(line, size, false);
            let x = dest.x + ((dest.w as f32 - tw) / 2.0) as i32;
            let base = dest.y + dest.h - (size * 0.6) as i32 - (n - 1 - i as i32) * (size * 1.35) as i32;
            for (dx, dy) in [(-2, 0), (2, 0), (0, -2), (0, 2), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                p.text(line, size, x + dx, base + dy, (0, 0, 0), false);
            }
            p.text(line, size, x, base, (255, 255, 255), false);
        }
    }

    /// Never drawn for its own sake: [`Player::tick`] is asked 60 times a second and says when there is a new picture. A film playing
    /// said so here, and the same picture was gone over again between its 24 a second.
    fn busy(&self) -> bool {
        false
    }

    fn tick(&mut self) -> bool {
        let mut changed = self.media_keys();
        let mut notes = Vec::new();
        if let Some(e) = &mut self.engine {
            let step = std::mem::take(&mut self.step);
            changed |= e.tick(step);
            notes = e.notes();
            // the slider went on while the last place was on its way
            if let Some((was, Some(at))) = self.scrub {
                if e.arrived() {
                    e.seek_as(at, Land::Key);
                    self.scrub = Some((was, None));
                }
            }
        }
        if self.said.is_some_and(|t| t.elapsed() >= SAID_FOR) {
            self.said = None;
            self.live.text.insert("status".into(), String::new());
            self.live.set_tooltip("status", "");
            changed = true;
        }
        for n in notes {
            let (Note::NoPicture(w) | Note::NoSound(w) | Note::Damaged(w)) = n;
            self.say(w);
            changed = true;
        }
        if self.engine.as_mut().is_some_and(|e| e.ended()) {
            if self.repeat {
                self.seek_to(0);
            } else {
                // played to the end: its place forgotten, the window back to the start
                if let Some(e) = &mut self.engine {
                    e.set_paused(true);
                    let (p, len) = (e.info.path.clone(), e.info.duration_ns);
                    self.settings.remember(&p, len, len);
                    e.seek(0);
                }
            }
            changed = true;
            self.show();
        }
        // the bars hide in full screen when the pointer rests
        let hide = self.bars_hidden();
        if hide != self.live.hidden.contains("seek") {
            self.show();
            changed = true;
        }
        if changed || self.engine.as_ref().is_some_and(|e| !e.paused()) {
            let before = self.live.text.get("time_at").cloned();
            self.times();
            changed |= self.live.text.get("time_at") != before.as_ref();
        }
        if self.saved_at.elapsed() > Duration::from_secs(30) && self.engine.as_ref().is_some_and(|e| !e.paused()) {
            self.keep_place();
        }
        // the screen stays on and unlocked while a film plays (a sound alone lets it go dark)
        let watched = self.playing() && self.film_size().is_some();
        if watched != self.watched {
            self.watched = watched;
            phai_ui::sys::keep_awake(watched);
        }
        changed
    }

    fn closing(&mut self) {
        self.keep_place();
        self.engine = None;
        self.scrub = None;
    }
}

impl Player {
    /// A slider moved (`done`: let go).
    fn slid(&mut self, id: &str, v: f32, done: bool) {
        match id {
            "volume" => self.set_volume(slid_to(v)),
            "seek" => {
                let len = self.engine.as_ref().map(|e| e.info.duration_ns).unwrap_or(0);
                let at = (v as f64 * len as f64) as u64;
                self.live.text.insert("time_at".into(), clock(at));
                self.scrub_to(at, done);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_menu_says_what_it_would_do() {
        let rows = |now: MenuNow| now.rows(crate::player_ui::menu_named("picture", false).unwrap()).into_iter().flat_map(|r| [vec![r.clone()], r.sub.clone()].concat()).collect::<Vec<_>>();
        let get = |v: &[MenuItem], id: &str| v.iter().find(|r| r.id == id).cloned().unwrap();
        let v = rows(MenuNow { film: true, playing: true, full: true, muted: true, ..Default::default() });
        assert_eq!(["play_pause", "fullscreen_menu", "mute_menu"].map(|i| get(&v, i).words), ["หยุดชั่วคราว", "ออกจากเต็มจอ", "เปิดเสียง"]);
        assert!(v.iter().all(|r| !r.off) && get(&v, "fit_window").checked);
        let v = rows(MenuNow { film: true, aspect: Some(16.0 / 9.0), ..Default::default() });
        assert_eq!(v.iter().filter(|r| r.checked).map(|r| r.id.as_str()).collect::<Vec<_>>(), ["aspect_16_9"]);
        assert_eq!(get(&v, "play_pause").words, "เล่น");
        assert!(!v.iter().any(|r| r.id == "recent"), "nothing left off");
        let v = rows(MenuNow { film: true, left: 4_824_000_000_000, ..Default::default() });
        assert_eq!(get(&v, "recent").words, "ดูต่อจาก 1:20:24");
        let v = rows(MenuNow::default());
        assert!(get(&v, "back_10").off && get(&v, "info").off && !get(&v, "open_file").off && !get(&v, "quit").off, "no film");
        assert!(!v.iter().any(|r| r.id.starts_with("in_") && r.sub.is_empty()), "every group has its rows");
    }

    #[test]
    fn the_pointer_hides_only_at_rest_in_full_screen() {
        let (short, long) = (BARS_FOR, BARS_FOR + Duration::from_millis(1));
        assert!(rests(true, long, false));
        assert!(!rests(true, short, false), "just moved");
        assert!(!rests(false, long, false), "in a window it stays");
        assert!(!rests(true, long, true), "a slider is being dragged");
    }

    #[test]
    fn the_volume_goes_past_a_hundred_and_is_kept() {
        assert_eq!((slid_to(0.0), slid_to(0.5), slid_to(0.51), slid_to(1.0)), (0.0, 1.0, 1.0, MOST));
        assert_eq!(slid_to(0.25), 0.5);
    }

    #[test]
    fn the_loudness_is_chosen_in_the_sound_menu_and_said_beside_its_slider() {
        let mut p = Player::open(std::env::temp_dir().join("phai-player-no-such-home"));
        p.still = true;
        let marked = |p: &Player| Program::menu_named(p, "audio").unwrap().into_iter().filter(|r| r.checked).map(|r| r.id).collect::<Vec<_>>();
        for (id, v, says) in [("loud_50", 0.5, "50%"), ("loud_100", 1.0, "100%"), ("loud_150", 1.5, "150%"), ("loud_200", MOST, "200%")] {
            p.menu(id);
            assert_eq!((p.settings.volume, p.live.text["volume_at"].as_str()), (v, says));
            assert_eq!(marked(&p), [id]);
        }
        p.menu("volume_down");
        assert_eq!((p.live.text["volume_at"].as_str(), marked(&p).len()), ("195%", 0), "between two rows none is marked");
        p.menu("mute_menu");
        assert_eq!(p.live.text["volume_at"], "ปิด");
        p.menu("loud_200");
        assert!(!p.settings.muted && marked(&p) == ["loud_200"], "chosen while muted: heard");
        // beside the picture's own menu too, with no film open
        let own = MenuNow { volume: 1.0, ..Default::default() }.rows(crate::player_ui::menu_named("picture", false).unwrap());
        let loud = own.iter().flat_map(|r| r.sub.iter()).find(|r| r.id == "loud_100").unwrap();
        assert!(loud.checked && !loud.off);
        assert_eq!((loudness("loud_900"), loudness("loud_"), loudness("volume_up")), (None, None, None));
        // room for its words, and none over another
        let r = |id| FORM.rect_live(p.area, &p.live, id).unwrap();
        assert!(r("time_len").right() <= r("subs").x && r("volume").right() <= r("volume_at").x && r("volume_at").right() <= r("full").x);
    }

    #[test]
    fn two_presses_on_the_picture_are_a_double_click() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut p = None;
        assert!(!again(&mut p, Some((100, 100)), t));
        assert!(again(&mut p, Some((103, 98)), t + ms(150)));
        assert!(!again(&mut p, Some((103, 98)), t + ms(300)), "a third is not another one");
        assert!(!again(&mut p, Some((300, 98)), t + ms(400)), "elsewhere");
        assert!(!again(&mut p, Some((300, 98)), t + ms(5000)), "much later");
        assert!(!again(&mut p, None, t + ms(5100)), "on a button");
        assert!(!again(&mut p, Some((300, 98)), t + ms(5200)));
    }

    #[test]
    fn a_film_is_placed_fitted_filled_or_at_an_aspect() {
        let s = Rect::new(0, 32, 960, 488);
        let r = place(1920, 1080, s, None, false);
        assert_eq!((r.w, r.h), (868, 488), "fitted by its height");
        assert_eq!(r.x, (960 - 868) / 2);
        let r = place(1920, 800, s, None, false);
        assert_eq!((r.w, r.h), (960, 400), "a wide film: bars above and below");
        let r = place(1920, 800, s, None, true);
        assert_eq!(r.h, 488, "filled: cut at the sides");
        assert!(r.w > 960);
        let r = place(1920, 1080, s, Some(4.0 / 3.0), false);
        assert_eq!((r.w, r.h), (651, 488));
        assert_eq!(place(0, 0, s, None, false), s, "no size: the screen");
    }

    #[test]
    fn the_place_left_off_is_remembered_and_bounded() {
        let mut s = Settings::default();
        let p = Path::new("/home/a/หนัง.mkv");
        s.remember(p, 5_000_000_000, 7_200_000_000_000);
        assert_eq!(s.resume_at(p), 0, "near the start: not kept");
        s.remember(p, 600_000_000_000, 7_200_000_000_000);
        assert_eq!(s.resume_at(p), 600_000_000_000);
        s.remember(p, 20_000_000_000, 7_200_000_000_000);
        assert_eq!(s.resume_at(p), 600_000_000_000, "opened again and only looked into: the place stays");
        s.remember(p, 301_000_000_000, 7_200_000_000_000);
        assert_eq!(s.resume_at(p), 301_000_000_000, "watched anew: the new place");
        s.remember(p, 7_190_000_000_000, 7_200_000_000_000);
        assert_eq!(s.resume_at(p), 0, "near the end: forgotten");
        for i in 0..(MOST_RESUME + 50) {
            s.remember(&PathBuf::from(format!("/f/{i}.mkv")), 60_000_000_000, 0);
        }
        assert_eq!(s.resume.len(), MOST_RESUME);
        assert_eq!(s.resume[0].0, PathBuf::from(format!("/f/{}.mkv", MOST_RESUME + 49)), "the latest first");
        // kept and read back
        let home = std::env::temp_dir().join(format!("phai-player-settings-{}", std::process::id()));
        s.volume = 0.3;
        s.save(&home);
        let back = Settings::load(&home);
        assert_eq!(back.volume, 0.3);
        assert_eq!(back.resume.len(), MOST_RESUME);
        let _ = std::fs::remove_dir_all(&home);
    }
}
