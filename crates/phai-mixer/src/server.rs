//! The sound server, with nothing of the machine in it: bytes come from programs and go back, frames are mixed when they are
//! asked for. Sockets, cards and clocks are [`crate::run`]'s, so all of this is tried anywhere.
//!
//! The protocol is PulseAudio's native one, versions 13 to 35, written from its messages' layout and compared with what
//! pipewire-pulse answers to the same questions (docs/results/phai-mixer-2026-12-30.md).
//!
//! What if:
//! - a program sends what is no command, or a number too large: it is told PROTOCOL and its connection ends; the others go on;
//! - it never reads: nothing more of its is read once 64 KB wait for it ([`Server::hungry`]), news is left out, and past 1 MB
//!   its connection ends;
//! - it dies: its streams fade in 5 ms and are gone;
//! - an output goes: its streams go on where sound goes now, and are told so; with none left there is [`NOTHING`], which
//!   keeps time and is heard by nobody.

use crate::control::{self, Of, Want};
use crate::kept::Kept;
use crate::play::{factor, volume_of, Buffer, Play, Ramp, DEFAULT, LOUDEST, NORM};
use crate::resample::Resampler;
use crate::sample::{position, position_name, usual, Format, Spec};
use phai_sound::mix::Louder;
use phai_sound::tags::{packet, Reader, Tags, COMMAND, HEAD};
use std::collections::{BTreeMap, VecDeque};

/// The protocol's version spoken here, and the oldest taken.
pub const VERSION: u32 = 35;
const OLDEST: u32 = 13;

const CLIENTS: usize = 64;
const STREAMS_EACH: usize = 32;
const STREAMS: usize = 128;
/// Bytes of sound all streams may hold together.
const ROOM: usize = 64 << 20;
const COMMAND_MOST: usize = 256 << 10;
const SOUND_MOST: usize = 16 << 20;
/// Bytes waiting for a program past which no more is read from it, and past which it is let go.
const SLOW: usize = 64 << 10;
const STUCK: usize = 1 << 20;
/// The rate where there is no card to say one.
pub const RATE: u32 = 48_000;
/// The output there is when there is none.
pub const NOTHING: &str = "auto_null";
/// What waits in the card, in milliseconds, when no program says what it wants ([`Buffer::card_ms`]).
pub const CARD_MS: u32 = 40;
/// What [`Louder`] holds.
const AHEAD_MS: u32 = 5;

/// The protocol's errors.
mod err {
    pub const ACCESS: u32 = 1;
    pub const COMMAND: u32 = 2;
    pub const INVALID: u32 = 3;
    pub const NOENTITY: u32 = 5;
    pub const PROTOCOL: u32 = 7;
    pub const MODINITFAILED: u32 = 14;
    pub const TOOLARGE: u32 = 18;
    pub const NOTSUPPORTED: u32 = 19;
    pub const NOEXTENSION: u32 = 21;
}

/// The protocol's commands, by their numbers.
#[allow(missing_docs)]
pub mod cmd {
    pub const ERROR: u32 = 0;
    pub const REPLY: u32 = 2;
    pub const CREATE_PLAYBACK_STREAM: u32 = 3;
    pub const DELETE_PLAYBACK_STREAM: u32 = 4;
    pub const CREATE_RECORD_STREAM: u32 = 5;
    pub const DELETE_RECORD_STREAM: u32 = 6;
    pub const EXIT: u32 = 7;
    pub const AUTH: u32 = 8;
    pub const SET_CLIENT_NAME: u32 = 9;
    pub const LOOKUP_SINK: u32 = 10;
    pub const LOOKUP_SOURCE: u32 = 11;
    pub const DRAIN_PLAYBACK_STREAM: u32 = 12;
    pub const STAT: u32 = 13;
    pub const GET_PLAYBACK_LATENCY: u32 = 14;
    pub const CREATE_UPLOAD_STREAM: u32 = 15;
    pub const PLAY_SAMPLE: u32 = 18;
    pub const REMOVE_SAMPLE: u32 = 19;
    pub const GET_SERVER_INFO: u32 = 20;
    pub const GET_SINK_INFO: u32 = 21;
    pub const GET_SINK_INFO_LIST: u32 = 22;
    pub const GET_SOURCE_INFO: u32 = 23;
    pub const GET_SOURCE_INFO_LIST: u32 = 24;
    pub const GET_MODULE_INFO: u32 = 25;
    pub const GET_MODULE_INFO_LIST: u32 = 26;
    pub const GET_CLIENT_INFO: u32 = 27;
    pub const GET_CLIENT_INFO_LIST: u32 = 28;
    pub const GET_SINK_INPUT_INFO: u32 = 29;
    pub const GET_SINK_INPUT_INFO_LIST: u32 = 30;
    pub const GET_SOURCE_OUTPUT_INFO: u32 = 31;
    pub const GET_SOURCE_OUTPUT_INFO_LIST: u32 = 32;
    pub const GET_SAMPLE_INFO: u32 = 33;
    pub const GET_SAMPLE_INFO_LIST: u32 = 34;
    pub const SUBSCRIBE: u32 = 35;
    pub const SET_SINK_VOLUME: u32 = 36;
    pub const SET_SINK_INPUT_VOLUME: u32 = 37;
    pub const SET_SOURCE_VOLUME: u32 = 38;
    pub const SET_SINK_MUTE: u32 = 39;
    pub const SET_SOURCE_MUTE: u32 = 40;
    pub const CORK_PLAYBACK_STREAM: u32 = 41;
    pub const FLUSH_PLAYBACK_STREAM: u32 = 42;
    pub const TRIGGER_PLAYBACK_STREAM: u32 = 43;
    pub const SET_DEFAULT_SINK: u32 = 44;
    pub const SET_DEFAULT_SOURCE: u32 = 45;
    pub const SET_PLAYBACK_STREAM_NAME: u32 = 46;
    pub const SET_RECORD_STREAM_NAME: u32 = 47;
    pub const KILL_CLIENT: u32 = 48;
    pub const KILL_SINK_INPUT: u32 = 49;
    pub const KILL_SOURCE_OUTPUT: u32 = 50;
    pub const LOAD_MODULE: u32 = 51;
    pub const UNLOAD_MODULE: u32 = 52;
    pub const GET_RECORD_LATENCY: u32 = 57;
    pub const CORK_RECORD_STREAM: u32 = 58;
    pub const FLUSH_RECORD_STREAM: u32 = 59;
    pub const PREBUF_PLAYBACK_STREAM: u32 = 60;
    pub const REQUEST: u32 = 61;
    pub const OVERFLOW: u32 = 62;
    pub const UNDERFLOW: u32 = 63;
    pub const PLAYBACK_STREAM_KILLED: u32 = 64;
    pub const RECORD_STREAM_KILLED: u32 = 65;
    pub const SUBSCRIBE_EVENT: u32 = 66;
    pub const MOVE_SINK_INPUT: u32 = 67;
    pub const MOVE_SOURCE_OUTPUT: u32 = 68;
    pub const SET_SINK_INPUT_MUTE: u32 = 69;
    pub const SUSPEND_SINK: u32 = 70;
    pub const SUSPEND_SOURCE: u32 = 71;
    pub const SET_PLAYBACK_STREAM_BUFFER_ATTR: u32 = 72;
    pub const SET_RECORD_STREAM_BUFFER_ATTR: u32 = 73;
    pub const UPDATE_PLAYBACK_STREAM_SAMPLE_RATE: u32 = 74;
    pub const UPDATE_RECORD_STREAM_SAMPLE_RATE: u32 = 75;
    pub const PLAYBACK_STREAM_MOVED: u32 = 78;
    pub const RECORD_STREAM_MOVED: u32 = 79;
    pub const UPDATE_RECORD_STREAM_PROPLIST: u32 = 80;
    pub const UPDATE_PLAYBACK_STREAM_PROPLIST: u32 = 81;
    pub const UPDATE_CLIENT_PROPLIST: u32 = 82;
    pub const REMOVE_RECORD_STREAM_PROPLIST: u32 = 83;
    pub const REMOVE_PLAYBACK_STREAM_PROPLIST: u32 = 84;
    pub const REMOVE_CLIENT_PROPLIST: u32 = 85;
    pub const STARTED: u32 = 86;
    pub const EXTENSION: u32 = 87;
    pub const GET_CARD_INFO: u32 = 88;
    pub const GET_CARD_INFO_LIST: u32 = 89;
    pub const SET_CARD_PROFILE: u32 = 90;
    pub const SET_SINK_PORT: u32 = 96;
    pub const SET_SOURCE_PORT: u32 = 97;
    pub const SET_SOURCE_OUTPUT_VOLUME: u32 = 98;
    pub const SET_SOURCE_OUTPUT_MUTE: u32 = 99;
    pub const SEND_OBJECT_MESSAGE: u32 = 104;
}

/// What a SUBSCRIBE_EVENT is about, and what became of it.
mod news {
    pub const SINK: u32 = 0;
    pub const SOURCE: u32 = 1;
    pub const SINK_INPUT: u32 = 2;
    pub const SOURCE_OUTPUT: u32 = 3;
    pub const MODULE: u32 = 4;
    pub const CLIENT: u32 = 5;
    pub const SERVER: u32 = 7;
    pub const NEW: u32 = 0;
    pub const CHANGE: u32 = 0x10;
    pub const REMOVE: u32 = 0x20;
}

/// What the server asks of the machine at once (a test's stand-in, or [`crate::run`]'s).
pub trait Host {
    /// A FIFO made in the person's own runtime folder, `file` being its whole path; `false`: not there, not allowed, or not made.
    fn make_pipe(&mut self, file: &str) -> bool;
    fn remove_pipe(&mut self, file: &str);
}

/// Who is at the other end, as the kernel says it.
#[derive(Debug, Clone, Default)]
pub struct Peer {
    pub pid: u32,
    /// The program's file.
    pub file: String,
}

/// Where an output's sound goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Way {
    Card { card: u32, device: u32 },
    Pipe { file: String, spec: Spec },
    Nothing,
}

pub struct Output {
    pub id: u32,
    pub name: String,
    pub words: String,
    pub way: Way,
    pub rate: u32,
    pub volume: [u32; 2],
    pub muted: bool,
    /// How often its sound was broken.
    pub gaps: u32,
    monitor: u32,
    /// The one with the most is used when the person chose none.
    rank: i32,
    playing: bool,
    level: Ramp,
    top: Louder,
    /// Frames mixed for it, and those of them not heard yet at `left_at` (microseconds).
    mixed: u64,
    left: u32,
    left_at: u64,
}

impl Output {
    fn new(id: u32, monitor: u32, name: &str, words: String, way: Way, rate: u32, rank: i32) -> Output {
        Output { id, monitor, name: name.into(), words, way, rate, volume: [NORM; 2], muted: false, gaps: 0, rank, playing: false, level: Ramp::at([1.0; 2]), top: Louder::to_full(rate), mixed: 0, left: 0, left_at: 0 }
    }
    fn set(&mut self, volume: [u32; 2], muted: bool) {
        (self.volume, self.muted) = (volume.map(|v| v.min(LOUDEST)), muted);
        self.level.go(if muted { [0.0; 2] } else { self.volume.map(factor) }, self.rate / 100);
        if !self.playing {
            // nobody hears it change
            self.level = Ramp::at(if muted { [0.0; 2] } else { self.volume.map(factor) });
        }
    }
    /// Frames the limiter holds.
    fn ahead(&self) -> u32 {
        self.rate / 200
    }
    /// Microseconds until what is mixed now is heard.
    fn latency(&self, now: u64) -> u64 {
        if !self.playing {
            return 0;
        }
        let gone = now.saturating_sub(self.left_at) * self.rate as u64 / 1_000_000;
        ((self.left as u64).saturating_sub(gone) + self.ahead() as u64) * 1_000_000 / self.rate as u64
    }
    fn percent(&self) -> u32 {
        percent(self.volume[0].max(self.volume[1]))
    }
}

fn percent(v: u32) -> u32 {
    ((v as u64 * 100 + NORM as u64 / 2) / NORM as u64) as u32
}
fn of_percent(p: u32) -> u32 {
    ((p.min(200) as u64 * NORM as u64 + 50) / 100) as u32
}

/// A microphone.
#[derive(Debug, Clone, PartialEq)]
pub struct Input {
    pub id: u32,
    pub name: String,
    pub words: String,
    pub card: u32,
    pub device: u32,
}

type Props = Vec<(String, String)>;

struct Stream {
    client: u32,
    channel: u32,
    output: u32,
    /// The output it was put on by name, whatever the others do.
    wish: Option<String>,
    /// Milliseconds of it the card is to hold.
    card: u32,
    play: Play,
    props: Props,
    /// Those that wait for its end: asked, and given a place in the mix.
    drains: Vec<u32>,
    marks: VecDeque<(u64, Vec<u32>)>,
    /// Deleted: only its fade is left.
    gone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hears {
    Input(u32),
    /// What an output plays.
    Output(u32),
}

impl Hears {
    fn microphone(self) -> bool {
        matches!(self, Hears::Input(_))
    }
}

struct Record {
    client: u32,
    channel: u32,
    from: Hears,
    /// It asked for this one, not for whichever is in use.
    wish: bool,
    spec: Spec,
    rate: Option<Resampler>,
    piece: u32,
    most: u32,
    held: bool,
    volume: Vec<u32>,
    muted: bool,
    allowed: Option<bool>,
    file: String,
    props: Props,
    waits: Vec<u8>,
    written: i64,
    sent: i64,
    changed: Vec<[f32; 2]>,
}

struct Module {
    id: u32,
    name: String,
    args: String,
    output: u32,
}

enum Body {
    Head,
    Command { left: usize, b: Vec<u8> },
    Sound { left: usize, stream: Option<u32> },
}

struct Client {
    peer: Peer,
    version: u32,
    props: Props,
    head: Vec<u8>,
    body: Body,
    out: Vec<u8>,
    sent: usize,
    mask: u32,
    channels: u32,
    dead: Option<&'static str>,
}

/// Properties kept: enough of each for people and programs to know a stream by, never all a program can send.
fn keep(p: Vec<(&str, &str)>) -> Props {
    p.into_iter().filter(|(k, v)| !k.is_empty() && k.len() <= 128 && v.len() <= 2048).take(64).map(|(k, v)| (k.into(), v.into())).collect()
}

fn prop<'a>(p: &'a Props, k: &str) -> Option<&'a str> {
    p.iter().find(|x| x.0 == k).map(|x| x.1.as_str()).filter(|v| !v.is_empty())
}

/// UPDATE_*_PROPLIST: 0 all new, 1 those not there yet, 2 those named put in place.
fn update(to: &mut Props, mode: u32, new: Props) -> bool {
    match mode {
        0 => *to = new,
        1 | 2 => {
            for (k, v) in new {
                match to.iter().position(|x| x.0 == k) {
                    Some(i) if mode == 2 => to[i].1 = v,
                    None if to.len() < 64 => to.push((k, v)),
                    _ => {}
                }
            }
        }
        _ => return false,
    }
    true
}

type Answer = Result<Option<Tags>, u32>;

/// A value the protocol says must be there.
macro_rules! want {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => return Err(err::PROTOCOL),
        }
    };
}

pub struct Server {
    host: Box<dyn Host>,
    pub outputs: Vec<Output>,
    pub inputs: Vec<Input>,
    pub kept: Kept,
    /// [`Server::kept`] is not what is on the disk.
    pub keep: bool,
    /// Something a watcher shows has changed.
    pub changed: bool,
    /// Microseconds on a clock that only goes on, and the time of day.
    pub now: u64,
    pub day: (u32, u32),
    /// Each command written to stderr.
    pub say: bool,
    pub user: String,
    pub machine: String,
    clients: BTreeMap<u32, Client>,
    streams: BTreeMap<u32, Stream>,
    records: BTreeMap<u32, Record>,
    modules: Vec<Module>,
    /// The programs (their files) somebody answered for.
    /// A program's file, whether it is of the microphone (else of what plays), and the answer: a yes to one is none to the other.
    rules: Vec<(String, bool, bool)>,
    /// The input chosen.
    input: Option<String>,
    used: Option<u32>,
    next: u32,
    flat: Vec<[f32; 2]>,
}

impl Server {
    pub fn new(host: Box<dyn Host>, kept: Kept) -> Server {
        let mut s = Server {
            host,
            outputs: vec![],
            inputs: vec![],
            kept,
            keep: false,
            changed: true,
            now: 0,
            day: (0, 0),
            say: false,
            user: String::new(),
            machine: String::new(),
            clients: BTreeMap::new(),
            streams: BTreeMap::new(),
            records: BTreeMap::new(),
            modules: vec![],
            rules: vec![],
            input: None,
            used: None,
            next: 0,
            flat: vec![],
        };
        s.places();
        s
    }

    fn id(&mut self) -> u32 {
        loop {
            self.next = self.next.wrapping_add(1);
            let n = self.next;
            // after four thousand million, only one that is not in use
            let taken = self.clients.contains_key(&n) || self.streams.contains_key(&n) || self.records.contains_key(&n) || self.outputs.iter().any(|o| o.id == n || o.monitor == n) || self.inputs.iter().any(|i| i.id == n) || self.modules.iter().any(|m| m.id == n);
            if n != 0 && n != DEFAULT && !taken {
                return n;
            }
        }
    }

    // ---- the machine's side ----

    /// The cards as they are now (`/proc/asound/pcm`).
    pub fn cards(&mut self, pcm: &str) {
        use phai_sound::alsa::abi;
        let found: Vec<(String, String, u32, u32, i32)> = abi::outputs(pcm)
            .into_iter()
            .take(32)
            .map(|(c, d, name)| {
                let up = name.to_ascii_uppercase();
                let screen = up.contains("HDMI") || up.contains("DP");
                let rank = if screen { 1000 } else { 2000 } - (c.min(99) * 10 + d.min(9)) as i32;
                (format!("phai.card{c}.dev{d}"), if screen { format!("จอ ({name})") } else { format!("ลำโพง ({name})") }, c, d, rank)
            })
            .collect();
        let there = |o: &Output| !matches!(o.way, Way::Card { .. }) || found.iter().any(|f| f.0 == o.name && f.1 == o.words);
        let gone: Vec<u32> = self.outputs.iter().filter(|o| !there(o)).map(|o| o.id).collect();
        gone.iter().for_each(|id| self.take_output(*id));
        for (name, words, card, device, rank) in found {
            if !self.outputs.iter().any(|o| o.name == name) {
                self.add_output(&name, words, Way::Card { card, device }, RATE, rank);
            }
        }
        let heard: Vec<Input> = abi::inputs(pcm).into_iter().take(32).map(|(card, device, n)| Input { id: 0, name: format!("phai.card{card}.mic{device}"), words: format!("ไมโครโฟน ({n})"), card, device }).collect();
        let same = |a: &Input, b: &Input| a.name == b.name && a.words == b.words;
        let gone: Vec<u32> = self.inputs.iter().filter(|i| !heard.iter().any(|h| same(h, i))).map(|i| i.id).collect();
        for id in gone {
            self.inputs.retain(|i| i.id != id);
            self.tell_all(news::SOURCE | news::REMOVE, id);
        }
        for mut i in heard {
            if !self.inputs.iter().any(|h| same(h, &i)) {
                i.id = self.id();
                self.tell_all(news::SOURCE | news::NEW, i.id);
                self.inputs.push(i);
            }
        }
        self.places();
    }

    fn add_output(&mut self, name: &str, words: String, way: Way, rate: u32, rank: i32) -> u32 {
        let (id, monitor) = (self.id(), self.id());
        let mut o = Output::new(id, monitor, name, words, way, rate, rank);
        if let Some((v, m)) = self.kept.output(name) {
            o.set(v, m);
        }
        self.outputs.push(o);
        self.tell_all(news::SINK | news::NEW, id);
        self.tell_all(news::SOURCE | news::NEW, monitor);
        id
    }

    fn take_output(&mut self, id: u32) {
        self.stopped(id);
        if let Some(i) = self.outputs.iter().position(|o| o.id == id) {
            let o = self.outputs.remove(i);
            self.tell_all(news::SINK | news::REMOVE, id);
            self.tell_all(news::SOURCE | news::REMOVE, o.monitor);
        }
    }

    /// Where sound goes: the newest choice that is there, else the best there is.
    pub fn in_use(&self) -> u32 {
        self.used.unwrap_or(0)
    }

    /// Everything put where it belongs after the outputs or the choice changed.
    fn places(&mut self) {
        let some = self.outputs.iter().any(|o| o.way != Way::Nothing);
        match self.outputs.iter().find(|o| o.way == Way::Nothing).map(|o| o.id) {
            Some(id) if some => self.take_output(id),
            None if !some => {
                self.add_output(NOTHING, "ไม่มีลำโพง".into(), Way::Nothing, RATE, 0);
            }
            _ => {}
        }
        let used = self.kept.prefer.iter().find_map(|n| self.outputs.iter().find(|o| o.name == *n)).or_else(|| self.outputs.iter().max_by_key(|o| o.rank)).map(|o| o.id);
        if used != self.used {
            self.used = used;
            self.tell_all(news::SERVER | news::CHANGE, DEFAULT);
        }
        let used = self.in_use();
        let moves: Vec<(u32, u32)> = self
            .streams
            .iter()
            .filter(|(_, s)| !s.gone)
            .map(|(id, s)| (*id, s.wish.as_ref().and_then(|w| self.outputs.iter().find(|o| o.name == *w)).map_or(used, |o| o.id)))
            .filter(|(id, to)| self.streams[id].output != *to)
            .collect();
        for (id, to) in moves {
            self.put(id, to);
        }
        let first = self.input_in_use().map(|i| i.id);
        let lost: Vec<u32> = self
            .records
            .iter()
            .filter(|(_, r)| match r.from {
                Hears::Input(i) => !self.inputs.iter().any(|x| x.id == i),
                Hears::Output(o) => !self.outputs.iter().any(|x| x.id == o),
            })
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            let r = self.records.get_mut(&id).unwrap();
            let to = match r.from {
                Hears::Input(_) => first.map(Hears::Input),
                Hears::Output(_) => Some(Hears::Output(used)),
            };
            match to {
                Some(to) if !r.wish => {
                    r.from = to;
                    self.moved_record(id);
                }
                _ => self.kill_record(id),
            }
        }
        self.changed = true;
    }

    fn input_in_use(&self) -> Option<&Input> {
        self.input.as_ref().and_then(|n| self.inputs.iter().find(|i| i.name == *n)).or(self.inputs.first())
    }

    /// A stream put on another output while it plays.
    fn put(&mut self, id: u32, to: u32) {
        let now = self.now;
        let Some(s) = self.streams.get_mut(&id) else { return };
        s.output = to;
        let ended: Vec<u32> = s.marks.drain(..).flat_map(|m| m.1).collect();
        let (client, channel, b) = (s.client, s.channel, s.play.buffer);
        for tag in ended {
            self.push(client, &Tags::command(cmd::REPLY, tag).packet());
        }
        let Some((name, latency)) = self.output(to).map(|o| (o.name.clone(), o.latency(now))) else { return };
        self.tell(client, cmd::PLAYBACK_STREAM_MOVED, |t| {
            t.u32(channel).u32(to).string(Some(&name)).bool(false).u32(b.most).u32(b.target).u32(b.before).u32(b.least).usec(latency);
        });
        self.tell_all(news::SINK_INPUT | news::CHANGE, id);
    }

    pub fn output(&self, id: u32) -> Option<&Output> {
        self.outputs.iter().find(|o| o.id == id)
    }
    fn output_mut(&mut self, id: u32) -> Option<&mut Output> {
        self.outputs.iter_mut().find(|o| o.id == id)
    }

    /// The card was opened, and plays at `rate`.
    pub fn opened(&mut self, id: u32, rate: u32) {
        if let Some(o) = self.output_mut(id) {
            if o.rate != rate {
                o.rate = rate;
                o.top = Louder::to_full(rate);
            }
            o.playing = true;
            self.changed = true;
        }
    }

    /// The card was closed, or lost: what was not heard never is.
    pub fn stopped(&mut self, id: u32) {
        let Some(o) = self.output_mut(id) else { return };
        if !o.playing {
            return;
        }
        (o.playing, o.left) = (false, 0);
        o.top.reset();
        let (v, m) = (o.volume, o.muted);
        o.set(v, m);
        self.heard(id, 0);
        self.streams.retain(|_, s| !(s.gone && s.output == id));
        self.changed = true;
    }

    /// The card has no sound left though more was due: a gap was heard.
    pub fn broken(&mut self, id: u32) {
        if let Some(o) = self.output_mut(id) {
            o.gaps = o.gaps.saturating_add(1);
        }
    }

    /// Whether anything would be heard on it now.
    pub fn active(&self, id: u32) -> bool {
        self.streams.values().any(|s| s.output == id && (s.play.active() || !s.marks.is_empty())) || self.records.values().any(|r| r.from == Hears::Output(id) && !r.held && r.allowed == Some(true))
    }

    /// Milliseconds of sound the output is to hold: as little as the one that wants it soonest needs.
    pub fn card_ms(&self, id: u32) -> u32 {
        self.streams.values().filter(|s| s.output == id && !s.gone && s.play.active()).map(|s| s.card).min().unwrap_or(CARD_MS)
    }

    /// Whether a program hears this input now, and may.
    pub fn listened(&self, id: u32) -> bool {
        self.records.values().any(|r| r.from == Hears::Input(id) && !r.held)
    }
    /// Whether one that may hears it: otherwise the microphone is not even opened.
    pub fn allowed(&self, id: u32) -> bool {
        self.records.values().any(|r| r.from == Hears::Input(id) && !r.held && r.allowed == Some(true))
    }

    /// The frames every stream on it can give now: a program that is late is waited for as long as the card has enough to play.
    pub fn has(&self, id: u32) -> usize {
        let Some(o) = self.output(id) else { return 0 };
        self.streams.values().filter(|s| s.output == id && !s.gone).filter_map(|s| s.play.has(o.rate)).min().unwrap_or(usize::MAX)
    }

    /// The next frames of an output.
    pub fn mix(&mut self, id: u32, out: &mut [[f32; 2]]) {
        out.fill([0.0; 2]);
        let Some(at) = self.outputs.iter().position(|o| o.id == id) else { return };
        let (rate, start, ahead) = (self.outputs[at].rate, self.outputs[at].mixed, self.outputs[at].ahead() as u64);
        let mut says: Vec<(u32, Tags)> = Vec::new();
        self.streams.retain(|_, s| {
            if s.output != id {
                return true;
            }
            let w = s.play.mix(out, rate);
            if s.gone {
                return s.play.active();
            }
            let news = |c: u32| {
                let mut t = Tags::command(c, DEFAULT);
                t.u32(s.channel);
                t
            };
            if w.started {
                says.push((s.client, news(cmd::STARTED)));
            }
            if w.dry {
                if self.say {
                    eprintln!("phai-mixer: {:.3}: stream of program {} had nothing more", self.now as f64 / 1e6, s.client);
                }
                let mut t = news(cmd::UNDERFLOW);
                if self.clients.get(&s.client).is_some_and(|c| c.version >= 23) {
                    t.i64(s.play.read);
                }
                says.push((s.client, t));
            }
            if let Some(e) = w.ended {
                s.marks.push_back((start + e as u64 + ahead, std::mem::take(&mut s.drains)));
            }
            if let Some(n) = s.play.ask() {
                let mut t = news(cmd::REQUEST);
                t.u32(n);
                says.push((s.client, t));
            }
            true
        });
        for (c, t) in says {
            self.push(c, &t.packet());
        }
        if self.records.values().any(|r| r.from == Hears::Output(id)) {
            let mut flat = std::mem::take(&mut self.flat);
            flat.clear();
            flat.extend_from_slice(out);
            self.hear(Hears::Output(id), &flat, rate);
            self.flat = flat;
        }
        let o = &mut self.outputs[at];
        for f in out.iter_mut() {
            let g = o.level.next();
            *f = [f[0] * g[0], f[1] * g[1]];
        }
        o.top.run(out.as_flattened_mut());
        o.mixed += out.len() as u64;
    }

    /// `left` frames of what was mixed are not heard yet.
    pub fn heard(&mut self, id: u32, left: u32) {
        let now = self.now;
        let Some(o) = self.output_mut(id) else { return };
        (o.left, o.left_at) = (left, now);
        let heard = o.mixed.saturating_sub(left as u64);
        let playing = o.playing;
        let mut done = Vec::new();
        for s in self.streams.values_mut().filter(|s| s.output == id) {
            while s.marks.front().is_some_and(|m| m.0 <= heard || !playing) {
                done.extend(s.marks.pop_front().unwrap().1.into_iter().map(|t| (s.client, t)));
            }
        }
        for (c, tag) in done {
            self.push(c, &Tags::command(cmd::REPLY, tag).packet());
        }
    }

    /// Sound from a microphone.
    pub fn microphone(&mut self, id: u32, frames: &[[f32; 2]], rate: u32) {
        self.hear(Hears::Input(id), frames, rate);
    }

    fn hear(&mut self, from: Hears, frames: &[[f32; 2]], rate: u32) {
        let mut says = Vec::new();
        for r in self.records.values_mut().filter(|r| r.from == from && !r.held) {
            if r.spec.rate != rate {
                if r.rate.as_ref().is_none_or(|x| x.rates() != (rate, r.spec.rate)) {
                    r.rate = Resampler::new(rate, r.spec.rate);
                }
            } else {
                r.rate = None;
            }
            let g = if r.muted || r.allowed != Some(true) { 0.0 } else { factor(r.volume.iter().copied().max().unwrap_or(NORM)) };
            r.changed.clear();
            let loud = frames.iter().map(|f| f.map(|v| v * g));
            match &mut r.rate {
                Some(x) => {
                    let l: Vec<[f32; 2]> = loud.collect();
                    x.run(&l, &mut r.changed);
                }
                None => r.changed.extend(loud),
            }
            let before = r.waits.len();
            r.spec.write(&r.changed, &mut r.waits);
            r.written += (r.waits.len() - before) as i64;
            let whole = r.waits.len() / r.piece as usize * r.piece as usize;
            for p in r.waits[..whole].chunks_exact(r.piece as usize) {
                says.push((r.client, packet(r.channel, p)));
            }
            r.sent += whole as i64;
            r.waits.drain(..whole);
        }
        for (c, p) in says {
            // one that does not read loses sound, not its connection
            if self.clients.get(&c).is_some_and(|c| c.out.len() - c.sent < 4 * SLOW) {
                self.push(c, &p);
            }
        }
    }

    // ---- the programs' side ----

    pub fn connect(&mut self, peer: Peer) -> Option<u32> {
        if self.clients.len() >= CLIENTS {
            return None;
        }
        let id = self.id();
        self.clients.insert(id, Client { peer, version: 0, props: vec![], head: vec![], body: Body::Head, out: vec![], sent: 0, mask: 0, channels: 0, dead: None });
        Some(id)
    }

    /// What waits to be sent to it.
    pub fn outbox(&self, id: u32) -> &[u8] {
        self.clients.get(&id).map_or(&[], |c| &c.out[c.sent..])
    }
    pub fn sent(&mut self, id: u32, n: usize) {
        if let Some(c) = self.clients.get_mut(&id) {
            c.sent += n;
            if c.sent >= c.out.len() {
                c.out.clear();
                c.sent = 0;
                if c.out.capacity() > SLOW {
                    c.out = Vec::new();
                }
            } else if c.sent > SLOW {
                c.out.drain(..c.sent);
                c.sent = 0;
            }
        }
    }
    /// Whether more may be read from it.
    pub fn hungry(&self, id: u32) -> bool {
        self.clients.get(&id).is_some_and(|c| c.dead.is_none() && c.out.len() - c.sent < SLOW)
    }
    /// Why its connection is to end, once what waits was offered to it.
    pub fn dead(&self, id: u32) -> Option<&'static str> {
        self.clients.get(&id).and_then(|c| c.dead)
    }

    /// Its connection is closed.
    pub fn left(&mut self, id: u32) {
        if self.clients.remove(&id).is_none() {
            return;
        }
        let of: Vec<u32> = self.streams.iter().filter(|(_, s)| s.client == id && !s.gone).map(|x| *x.0).collect();
        of.into_iter().for_each(|s| self.end_stream(s));
        let of: Vec<u32> = self.records.iter().filter(|(_, r)| r.client == id).map(|x| *x.0).collect();
        of.into_iter().for_each(|r| self.end_record(r));
        self.tell_all(news::CLIENT | news::REMOVE, id);
    }

    fn end_stream(&mut self, id: u32) {
        let Some(s) = self.streams.get_mut(&id) else { return };
        s.gone = true;
        s.marks.clear();
        s.play.flush();
        s.play.held = false;
        let playing = s.play.active();
        let o = s.output;
        if !playing || !self.output(o).is_some_and(|o| o.playing) {
            self.streams.remove(&id);
        }
        self.tell_all(news::SINK_INPUT | news::REMOVE, id);
    }
    fn end_record(&mut self, id: u32) {
        if self.records.remove(&id).is_some() {
            self.tell_all(news::SOURCE_OUTPUT | news::REMOVE, id);
        }
    }
    fn kill_stream(&mut self, id: u32) {
        let Some((c, ch)) = self.streams.get(&id).map(|s| (s.client, s.channel)) else { return };
        self.end_stream(id);
        self.tell(c, cmd::PLAYBACK_STREAM_KILLED, |t| {
            t.u32(ch);
        });
    }
    fn kill_record(&mut self, id: u32) {
        let Some((c, ch)) = self.records.get(&id).map(|s| (s.client, s.channel)) else { return };
        self.end_record(id);
        self.tell(c, cmd::RECORD_STREAM_KILLED, |t| {
            t.u32(ch);
        });
    }

    fn push(&mut self, id: u32, b: &[u8]) {
        if let Some(c) = self.clients.get_mut(&id).filter(|c| c.dead.is_none()) {
            if c.out.len() - c.sent + b.len() > STUCK + SLOW {
                c.dead = Some("it does not read what it is sent");
            } else {
                c.out.extend_from_slice(b);
            }
        }
    }
    fn tell(&mut self, id: u32, command: u32, f: impl FnOnce(&mut Tags)) {
        let mut t = Tags::command(command, DEFAULT);
        f(&mut t);
        self.push(id, &t.packet());
    }
    /// News for those who asked for it.
    fn tell_all(&mut self, what: u32, index: u32) {
        self.changed = true;
        let mut t = Tags::command(cmd::SUBSCRIBE_EVENT, DEFAULT);
        t.u32(what).u32(index);
        let p = t.packet();
        for c in self.clients.values_mut().filter(|c| c.dead.is_none() && c.mask & 1 << (what & 15) != 0) {
            if c.out.len() - c.sent < SLOW {
                c.out.extend_from_slice(&p);
            }
        }
    }

    /// Bytes from a program, in any pieces.
    pub fn receive(&mut self, id: u32, mut b: &[u8]) {
        while !b.is_empty() {
            let Some(c) = self.clients.get_mut(&id).filter(|c| c.dead.is_none()) else { return };
            match &mut c.body {
                Body::Head => {
                    let n = (HEAD - c.head.len()).min(b.len());
                    c.head.extend_from_slice(&b[..n]);
                    b = &b[n..];
                    if c.head.len() == HEAD {
                        self.begin(id);
                    }
                }
                Body::Command { left, b: whole } => {
                    let n = (*left).min(b.len());
                    whole.extend_from_slice(&b[..n]);
                    *left -= n;
                    b = &b[n..];
                    if *left == 0 {
                        let whole = std::mem::take(whole);
                        c.body = Body::Head;
                        self.command(id, &whole);
                    }
                }
                Body::Sound { left, stream } => {
                    let n = (*left).min(b.len());
                    *left -= n;
                    let to = *stream;
                    if *left == 0 {
                        c.body = Body::Head;
                    }
                    if let Some(s) = to {
                        self.sound(s, &b[..n]);
                    }
                    b = &b[n..];
                }
            }
        }
    }

    /// A packet's descriptor came.
    fn begin(&mut self, id: u32) {
        let c = self.clients.get_mut(&id).unwrap();
        let w: Vec<u32> = c.head.chunks_exact(4).map(|w| u32::from_be_bytes([w[0], w[1], w[2], w[3]])).collect();
        c.head.clear();
        let (len, channel, by, flags) = (w[0] as usize, w[1], ((w[2] as u64) << 32 | w[3] as u64) as i64, w[4]);
        // shared memory was never agreed to
        if flags & 0xFF00_0000 != 0 {
            c.dead = Some("it speaks of memory nobody shared");
            return;
        }
        if channel == COMMAND {
            if len == 0 || len > COMMAND_MOST {
                c.dead = Some("a command of no length there is");
            } else {
                c.body = Body::Command { left: len, b: Vec::with_capacity(len.min(4096)) };
            }
            return;
        }
        if len > SOUND_MOST || c.version == 0 {
            c.dead = Some("sound of no length there is");
            return;
        }
        if len == 0 {
            return;
        }
        let stream = self.streams.iter_mut().find(|(_, s)| s.client == id && s.channel == channel && !s.gone);
        // what comes for a stream just deleted is passed over
        let to = match stream {
            Some((n, s)) => {
                if len % s.play.spec.frame() != 0 || !s.play.seek(by, flags & 0xFF) {
                    c.dead = Some("sound in broken frames, or for no place there is");
                    return;
                }
                Some(*n)
            }
            None => None,
        };
        c.body = Body::Sound { left: len, stream: to };
    }

    fn sound(&mut self, id: u32, b: &[u8]) {
        let room = ROOM.saturating_sub(self.streams.values().map(|s| s.play.holds()).sum());
        let Some(s) = self.streams.get_mut(&id).filter(|s| !s.gone) else { return };
        if !s.play.give(b, room) {
            let (c, ch) = (s.client, s.channel);
            self.tell(c, cmd::OVERFLOW, |t| {
                t.u32(ch);
            });
        }
    }

    fn command(&mut self, id: u32, b: &[u8]) {
        let mut r = Reader::new(b);
        let (Some(command), Some(tag)) = (r.u32(), r.u32()) else {
            self.clients.get_mut(&id).unwrap().dead = Some("what it sent is no command");
            return;
        };
        let known = self.clients[&id].version != 0;
        if !known && command != cmd::AUTH {
            self.clients.get_mut(&id).unwrap().dead = Some("a command before it said who it is");
            return;
        }
        let said = self.answer(id, command, tag, &mut r);
        if self.say {
            let c = &self.clients[&id];
            eprintln!("phai-mixer: {} ({}): command {command}{}", prop(&c.props, "application.name").unwrap_or("?"), c.peer.pid, match &said {
                Err(e) => format!(" refused, {e}"),
                _ => String::new(),
            });
        }
        match said {
            Ok(Some(t)) => self.push(id, &t.packet()),
            Ok(None) => {}
            Err(e) => {
                let mut t = Tags::command(cmd::ERROR, tag);
                t.u32(e);
                self.push(id, &t.packet());
                if e == err::PROTOCOL {
                    if let Some(c) = self.clients.get_mut(&id) {
                        c.dead = Some("a command that cannot be read");
                    }
                }
            }
        }
    }

    fn version(&self, id: u32) -> u32 {
        self.clients.get(&id).map_or(0, |c| c.version)
    }

    /// The stream a program means by its channel.
    fn stream_of(&self, client: u32, channel: u32) -> Result<u32, u32> {
        self.streams.iter().find(|(_, s)| s.client == client && s.channel == channel && !s.gone).map(|s| *s.0).ok_or(err::NOENTITY)
    }
    fn record_of(&self, client: u32, channel: u32) -> Result<u32, u32> {
        self.records.iter().find(|(_, s)| s.client == client && s.channel == channel).map(|s| *s.0).ok_or(err::NOENTITY)
    }

    /// An output by its number or its name; neither, or the name of the default: the one in use.
    fn sink(&self, index: u32, name: Option<&str>) -> Result<u32, u32> {
        if index != DEFAULT {
            return self.output(index).map(|o| o.id).ok_or(err::NOENTITY);
        }
        match name {
            None | Some("" | "@DEFAULT_SINK@") => Ok(self.in_use()),
            Some(n) => self.outputs.iter().find(|o| o.name == n).map(|o| o.id).ok_or(err::NOENTITY),
        }
    }
    fn source(&self, index: u32, name: Option<&str>) -> Result<Hears, u32> {
        let input = |i: &Input| Hears::Input(i.id);
        if index != DEFAULT {
            return self.inputs.iter().find(|i| i.id == index).map(input).or_else(|| self.outputs.iter().find(|o| o.monitor == index).map(|o| Hears::Output(o.id))).ok_or(err::NOENTITY);
        }
        match name {
            // no microphone: what plays is not given in its place
            None | Some("" | "@DEFAULT_SOURCE@") => self.input_in_use().map(input).ok_or(err::NOENTITY),
            Some("@DEFAULT_MONITOR@") => Ok(Hears::Output(self.in_use())),
            Some(n) => self.inputs.iter().find(|i| i.name == n).map(input).or_else(|| self.outputs.iter().find(|o| n.strip_suffix(".monitor") == Some(&o.name)).map(|o| Hears::Output(o.id))).ok_or(err::NOENTITY),
        }
    }
    fn source_name(&self, h: Hears) -> (u32, String) {
        match h {
            Hears::Input(i) => (i, self.inputs.iter().find(|x| x.id == i).map(|x| x.name.clone()).unwrap_or_default()),
            Hears::Output(o) => self.output(o).map(|o| (o.monitor, format!("{}.monitor", o.name))).unwrap_or_default(),
        }
    }

    fn answer(&mut self, id: u32, command: u32, tag: u32, r: &mut Reader) -> Answer {
        let mut t = Tags::command(cmd::REPLY, tag);
        let v = self.version(id);
        match command {
            cmd::AUTH => {
                let version = want!(r.u32()) & 0xFFFF;
                want!(r.bytes());
                if version < OLDEST {
                    return Err(err::PROTOCOL);
                }
                if v == 0 {
                    self.clients.get_mut(&id).unwrap().version = version.min(VERSION);
                    self.tell_all(news::CLIENT | news::NEW, id);
                }
                // no shared memory: its bits stay down
                t.u32(VERSION);
            }
            cmd::SET_CLIENT_NAME => {
                let p = keep(want!(r.props()));
                update(&mut self.clients.get_mut(&id).unwrap().props, 2, p);
                self.tell_all(news::CLIENT | news::CHANGE, id);
                t.u32(id);
            }
            cmd::CREATE_PLAYBACK_STREAM => self.create(id, r, &mut t)?,
            cmd::CREATE_RECORD_STREAM => self.create_record(id, r, &mut t)?,
            cmd::DELETE_PLAYBACK_STREAM => {
                let s = self.stream_of(id, want!(r.u32()))?;
                self.end_stream(s);
            }
            cmd::DELETE_RECORD_STREAM => {
                let s = self.record_of(id, want!(r.u32()))?;
                self.end_record(s);
            }
            cmd::CORK_PLAYBACK_STREAM => {
                let (s, on) = (self.stream_of(id, want!(r.u32()))?, want!(r.bool()));
                self.streams.get_mut(&s).unwrap().play.hold(on);
                self.tell_all(news::SINK_INPUT | news::CHANGE, s);
            }
            cmd::FLUSH_PLAYBACK_STREAM | cmd::TRIGGER_PLAYBACK_STREAM | cmd::PREBUF_PLAYBACK_STREAM => {
                let n = self.stream_of(id, want!(r.u32()))?;
                let s = self.streams.get_mut(&n).unwrap();
                match command {
                    cmd::FLUSH_PLAYBACK_STREAM => {
                        s.play.flush();
                        // nothing is left to wait for
                        s.play.ending = false;
                        for tag in std::mem::take(&mut s.drains) {
                            self.push(id, &Tags::command(cmd::REPLY, tag).packet());
                        }
                        self.ask(n);
                    }
                    cmd::TRIGGER_PLAYBACK_STREAM => s.play.begin(),
                    _ => s.play.wait_for_enough(),
                }
            }
            cmd::DRAIN_PLAYBACK_STREAM => {
                let n = self.stream_of(id, want!(r.u32()))?;
                let s = self.streams.get_mut(&n).unwrap();
                if s.drains.len() >= 16 {
                    return Err(err::TOOLARGE);
                }
                if s.play.holds() < s.play.spec.frame() && s.play.between() == 0 {
                    // all is in the mix already: heard when the card has played what it holds now
                    let o = self.outputs.iter().find(|o| o.id == s.output);
                    match o.filter(|o| o.playing) {
                        Some(o) => {
                            s.marks.push_back((o.mixed + o.ahead() as u64, vec![tag]));
                            return Ok(None);
                        }
                        None => return Ok(Some(t)),
                    }
                }
                s.drains.push(tag);
                s.play.ending = true;
                return Ok(None);
            }
            cmd::GET_PLAYBACK_LATENCY => {
                let (n, time) = (self.stream_of(id, want!(r.u32()))?, want!(r.time()));
                let s = &self.streams[&n];
                let o = self.output(s.output).ok_or(err::NOENTITY)?;
                let between = s.play.between() as u64 * 1_000_000 / s.play.spec.rate as u64;
                let us = |frames: u64| frames * 1_000_000 / o.rate as u64;
                let on = s.play.running();
                t.usec(o.latency(self.now) + between).usec(0).bool(on).time(time).time(self.day).i64(s.play.written).i64(s.play.read);
                t.u64(if on { 0 } else { us(s.play.dry_for) }).u64(if on { us(s.play.playing_for) } else { 0 });
            }
            cmd::GET_RECORD_LATENCY => {
                let (n, time) = (self.record_of(id, want!(r.u32()))?, want!(r.time()));
                let s = &self.records[&n];
                t.usec(0).usec(10_000).bool(!s.held).time(time).time(self.day).i64(s.written).i64(s.sent);
            }
            cmd::CORK_RECORD_STREAM => {
                let (n, on) = (self.record_of(id, want!(r.u32()))?, want!(r.bool()));
                self.records.get_mut(&n).unwrap().held = on;
                self.tell_all(news::SOURCE_OUTPUT | news::CHANGE, n);
            }
            cmd::FLUSH_RECORD_STREAM => {
                let n = self.record_of(id, want!(r.u32()))?;
                let s = self.records.get_mut(&n).unwrap();
                s.waits.clear();
                s.sent = s.written;
            }
            cmd::SET_PLAYBACK_STREAM_BUFFER_ATTR => {
                let n = self.stream_of(id, want!(r.u32()))?;
                let asked = Buffer { most: want!(r.u32()), target: want!(r.u32()), before: want!(r.u32()), least: want!(r.u32()) };
                let ours = want!(r.bool());
                let s = self.streams.get_mut(&n).unwrap();
                s.card = Buffer::card_ms(&s.play.spec, asked.target);
                let b = Buffer::settle(&s.play.spec, asked, ours, s.card + AHEAD_MS);
                s.play.buffer = b;
                let latency = (s.card + AHEAD_MS) as u64 * 1000;
                t.u32(b.most).u32(b.target).u32(b.before).u32(b.least).usec(latency);
                self.ask(n);
            }
            cmd::SET_RECORD_STREAM_BUFFER_ATTR => {
                let n = self.record_of(id, want!(r.u32()))?;
                let (most, piece) = (want!(r.u32()), want!(r.u32()));
                let s = self.records.get_mut(&n).unwrap();
                (s.most, s.piece) = pieces(&s.spec, most, piece);
                t.u32(s.most).u32(s.piece).usec(10_000);
            }
            cmd::UPDATE_PLAYBACK_STREAM_SAMPLE_RATE | cmd::UPDATE_RECORD_STREAM_SAMPLE_RATE => {
                let (ch, rate) = (want!(r.u32()), want!(r.u32()));
                if !crate::sample::RATES.contains(&rate) {
                    return Err(err::INVALID);
                }
                if command == cmd::UPDATE_PLAYBACK_STREAM_SAMPLE_RATE {
                    let n = self.stream_of(id, ch)?;
                    self.streams.get_mut(&n).unwrap().play.change_rate(rate);
                } else {
                    let n = self.record_of(id, ch)?;
                    self.records.get_mut(&n).unwrap().spec.rate = rate;
                }
            }
            cmd::SET_PLAYBACK_STREAM_NAME | cmd::SET_RECORD_STREAM_NAME => {
                let (ch, name) = (want!(r.u32()), want!(want!(r.string())));
                let new = keep(vec![("media.name", name)]);
                self.properties(id, command == cmd::SET_PLAYBACK_STREAM_NAME, ch, |p| update(p, 2, new))?;
            }
            cmd::UPDATE_PLAYBACK_STREAM_PROPLIST | cmd::UPDATE_RECORD_STREAM_PROPLIST => {
                let (ch, mode, new) = (want!(r.u32()), want!(r.u32()), keep(want!(r.props())));
                self.properties(id, command == cmd::UPDATE_PLAYBACK_STREAM_PROPLIST, ch, |p| update(p, mode, new))?;
            }
            cmd::REMOVE_PLAYBACK_STREAM_PROPLIST | cmd::REMOVE_RECORD_STREAM_PROPLIST => {
                let ch = want!(r.u32());
                let names = want!(names(r));
                self.properties(id, command == cmd::REMOVE_PLAYBACK_STREAM_PROPLIST, ch, |p| {
                    p.retain(|x| !names.contains(&x.0.as_str()));
                    true
                })?;
            }
            cmd::UPDATE_CLIENT_PROPLIST => {
                let (mode, new) = (want!(r.u32()), keep(want!(r.props())));
                if !update(&mut self.clients.get_mut(&id).unwrap().props, mode, new) {
                    return Err(err::INVALID);
                }
                self.tell_all(news::CLIENT | news::CHANGE, id);
            }
            cmd::REMOVE_CLIENT_PROPLIST => {
                let names = want!(names(r));
                self.clients.get_mut(&id).unwrap().props.retain(|x| !names.contains(&x.0.as_str()));
            }
            cmd::SUBSCRIBE => {
                let mask = want!(r.u32());
                self.clients.get_mut(&id).unwrap().mask = mask;
            }
            cmd::STAT => {
                let held: usize = self.streams.values().map(|s| s.play.holds()).sum();
                t.u32(self.streams.len() as u32).u32(held as u32).u32(self.streams.len() as u32).u32(held as u32).u32(0);
            }
            cmd::GET_SERVER_INFO => {
                let o = self.output(self.in_use()).ok_or(err::NOENTITY)?;
                t.string(Some("phai-mixer")).string(Some("15.0.0")).string(Some(&self.user)).string(Some(&self.machine));
                t.sample_spec(Format::F32Le as u8, 2, o.rate).string(Some(&o.name)).string(self.input_in_use().map(|i| i.name.as_str())).u32(0x5048_4149);
                if v >= 15 {
                    t.channel_map(&[1, 2]);
                }
            }
            cmd::LOOKUP_SINK => {
                let name = want!(r.string());
                t.u32(self.sink(DEFAULT, name)?);
            }
            cmd::LOOKUP_SOURCE => {
                let name = want!(r.string());
                t.u32(self.source_name(self.source(DEFAULT, name)?).0);
            }
            cmd::GET_SINK_INFO => {
                let n = self.sink(want!(r.u32()), want!(r.string()))?;
                self.sink_info(self.output(n).unwrap(), v, &mut t);
            }
            cmd::GET_SINK_INFO_LIST => self.outputs.iter().for_each(|o| self.sink_info(o, v, &mut t)),
            cmd::GET_SOURCE_INFO => {
                let h = self.source(want!(r.u32()), want!(r.string()))?;
                self.source_info(h, v, &mut t);
            }
            cmd::GET_SOURCE_INFO_LIST => {
                let all: Vec<Hears> = self.outputs.iter().map(|o| Hears::Output(o.id)).chain(self.inputs.iter().map(|i| Hears::Input(i.id))).collect();
                all.into_iter().for_each(|h| self.source_info(h, v, &mut t));
            }
            cmd::GET_CLIENT_INFO => {
                let n = want!(r.u32());
                self.client_info(n, self.clients.get(&n).ok_or(err::NOENTITY)?, &mut t);
            }
            cmd::GET_CLIENT_INFO_LIST => self.clients.iter().filter(|c| c.1.version != 0).for_each(|(n, c)| self.client_info(*n, c, &mut t)),
            cmd::GET_SINK_INPUT_INFO => {
                let n = want!(r.u32());
                self.stream_info(n, self.streams.get(&n).filter(|s| !s.gone).ok_or(err::NOENTITY)?, v, &mut t);
            }
            cmd::GET_SINK_INPUT_INFO_LIST => self.streams.iter().filter(|s| !s.1.gone).for_each(|(n, s)| self.stream_info(*n, s, v, &mut t)),
            cmd::GET_SOURCE_OUTPUT_INFO => {
                let n = want!(r.u32());
                self.record_info(n, self.records.get(&n).ok_or(err::NOENTITY)?, v, &mut t);
            }
            cmd::GET_SOURCE_OUTPUT_INFO_LIST => self.records.iter().for_each(|(n, s)| self.record_info(*n, s, v, &mut t)),
            cmd::GET_MODULE_INFO => {
                let n = want!(r.u32());
                module_info(self.modules.iter().find(|m| m.id == n).ok_or(err::NOENTITY)?, v, &mut t);
            }
            cmd::GET_MODULE_INFO_LIST => self.modules.iter().for_each(|m| module_info(m, v, &mut t)),
            cmd::GET_SAMPLE_INFO_LIST | cmd::GET_CARD_INFO_LIST => {}
            cmd::GET_SAMPLE_INFO | cmd::PLAY_SAMPLE | cmd::REMOVE_SAMPLE | cmd::GET_CARD_INFO | cmd::SET_CARD_PROFILE | cmd::SET_SINK_PORT | cmd::SET_SOURCE_PORT => return Err(err::NOENTITY),
            cmd::CREATE_UPLOAD_STREAM | cmd::SEND_OBJECT_MESSAGE => return Err(err::NOTSUPPORTED),
            cmd::EXTENSION => return Err(err::NOEXTENSION),
            cmd::EXIT => return Err(err::ACCESS),
            // an output sleeps by itself when nothing plays
            cmd::SUSPEND_SINK | cmd::SUSPEND_SOURCE => {
                want!(r.u32());
                want!(r.string());
                want!(r.bool());
            }
            cmd::SET_SINK_VOLUME => {
                let (index, name, vol) = (want!(r.u32()), want!(r.string()), want!(r.volume()));
                let n = self.sink(index, name)?;
                let l = *vol.first().ok_or(err::INVALID)?;
                let muted = self.output(n).unwrap().muted;
                self.set_output(n, [l, vol.get(1).copied().unwrap_or(l)], muted);
            }
            cmd::SET_SINK_MUTE => {
                let (index, name, on) = (want!(r.u32()), want!(r.string()), want!(r.bool()));
                let n = self.sink(index, name)?;
                let vol = self.output(n).unwrap().volume;
                self.set_output(n, vol, on);
            }
            cmd::SET_SINK_INPUT_VOLUME | cmd::SET_SINK_INPUT_MUTE => {
                let n = want!(r.u32());
                let (vol, on) = if command == cmd::SET_SINK_INPUT_VOLUME { (Some(want!(r.volume())), None) } else { (None, Some(want!(r.bool()))) };
                if vol.as_ref().is_some_and(|v| v.is_empty()) {
                    return Err(err::INVALID);
                }
                let by = self.clients.get(&id).map(|_| id);
                self.set_stream(n, vol, on, by).map_err(|_| err::NOENTITY)?;
            }
            cmd::SET_SOURCE_VOLUME | cmd::SET_SOURCE_MUTE => {
                // each listener has its own volume; the microphone's is the card's
                want!(r.u32());
                want!(r.string());
                return Err(err::NOTSUPPORTED);
            }
            cmd::SET_SOURCE_OUTPUT_VOLUME | cmd::SET_SOURCE_OUTPUT_MUTE => {
                let n = want!(r.u32());
                let (vol, on) = if command == cmd::SET_SOURCE_OUTPUT_VOLUME { (Some(want!(r.volume())), None) } else { (None, Some(want!(r.bool()))) };
                let s = self.records.get_mut(&n).ok_or(err::NOENTITY)?;
                if let Some(v) = vol.filter(|v| !v.is_empty()) {
                    s.volume = vec![v[0].min(LOUDEST); s.spec.channels()];
                }
                s.muted = on.unwrap_or(s.muted);
                self.tell_all(news::SOURCE_OUTPUT | news::CHANGE, n);
            }
            cmd::SET_DEFAULT_SINK => {
                let name = want!(r.string()).ok_or(err::INVALID)?;
                let n = self.sink(DEFAULT, Some(name))?;
                self.choose(n);
            }
            cmd::SET_DEFAULT_SOURCE => {
                let name = want!(r.string()).ok_or(err::INVALID)?;
                match self.source(DEFAULT, Some(name))? {
                    Hears::Input(i) => self.input = self.inputs.iter().find(|x| x.id == i).map(|x| x.name.clone()),
                    Hears::Output(_) => return Err(err::NOTSUPPORTED),
                }
                self.tell_all(news::SERVER | news::CHANGE, DEFAULT);
            }
            cmd::MOVE_SINK_INPUT => {
                let (n, index, name) = (want!(r.u32()), want!(r.u32()), want!(r.string()));
                let to = self.sink(index, name)?;
                self.move_stream(n, Some(to)).map_err(|_| err::NOENTITY)?;
            }
            cmd::MOVE_SOURCE_OUTPUT => {
                let (n, index, name) = (want!(r.u32()), want!(r.u32()), want!(r.string()));
                let to = self.source(index, name)?;
                let s = self.records.get_mut(&n).ok_or(err::NOENTITY)?;
                // from the microphone to what plays, or back: another thing to allow
                if s.from.microphone() != to.microphone() {
                    s.allowed = self.rules.iter().find(|r| !s.file.is_empty() && r.0 == s.file && r.1 == to.microphone()).map(|r| r.2);
                }
                (s.from, s.wish) = (to, true);
                self.moved_record(n);
            }
            cmd::KILL_CLIENT => {
                let n = want!(r.u32());
                let c = self.clients.get_mut(&n).ok_or(err::NOENTITY)?;
                c.dead = Some("another program ended it");
                if n == id {
                    return Ok(None);
                }
            }
            cmd::KILL_SINK_INPUT => {
                let n = want!(r.u32());
                self.streams.get(&n).filter(|s| !s.gone).ok_or(err::NOENTITY)?;
                self.kill_stream(n);
            }
            cmd::KILL_SOURCE_OUTPUT => {
                let n = want!(r.u32());
                self.records.get(&n).ok_or(err::NOENTITY)?;
                self.kill_record(n);
            }
            cmd::LOAD_MODULE => {
                let (name, args) = (want!(want!(r.string())), want!(r.string()).unwrap_or(""));
                t.u32(self.load(name, args)?);
            }
            cmd::UNLOAD_MODULE => {
                let n = want!(r.u32());
                let i = self.modules.iter().position(|m| m.id == n).ok_or(err::NOENTITY)?;
                let m = self.modules.remove(i);
                if let Some(Way::Pipe { file, .. }) = self.output(m.output).map(|o| o.way.clone()) {
                    self.host.remove_pipe(&file);
                }
                self.take_output(m.output);
                self.tell_all(news::MODULE | news::REMOVE, n);
                self.places();
            }
            _ => return Err(err::COMMAND),
        }
        Ok(Some(t))
    }

    /// Asks a stream's program for more, if there is room for it.
    fn ask(&mut self, id: u32) {
        if let Some((c, ch, n)) = self.streams.get_mut(&id).and_then(|s| s.play.ask().map(|n| (s.client, s.channel, n))) {
            self.tell(c, cmd::REQUEST, |t| {
                t.u32(ch).u32(n);
            });
        }
    }

    fn properties(&mut self, client: u32, plays: bool, channel: u32, f: impl FnOnce(&mut Props) -> bool) -> Result<(), u32> {
        let (n, what) = if plays { (self.stream_of(client, channel)?, news::SINK_INPUT) } else { (self.record_of(client, channel)?, news::SOURCE_OUTPUT) };
        let p = if plays { &mut self.streams.get_mut(&n).unwrap().props } else { &mut self.records.get_mut(&n).unwrap().props };
        if !f(p) {
            return Err(err::INVALID);
        }
        self.tell_all(what | news::CHANGE, n);
        Ok(())
    }

    fn room_for_one(&self, client: u32) -> Result<(), u32> {
        let of = self.streams.values().filter(|s| s.client == client).count() + self.records.values().filter(|s| s.client == client).count();
        if of >= STREAMS_EACH || self.streams.len() + self.records.len() >= STREAMS { Err(err::TOOLARGE) } else { Ok(()) }
    }

    fn create(&mut self, id: u32, r: &mut Reader, t: &mut Tags) -> Result<(), u32> {
        let v = self.version(id);
        let (format, channels, rate) = want!(r.sample_spec());
        let map = want!(r.channel_map()).to_vec();
        let (index, name) = (want!(r.u32()), want!(r.string()));
        let most = want!(r.u32());
        let held = want!(r.bool());
        let (target, before, least, _together) = (want!(r.u32()), want!(r.u32()), want!(r.u32()), want!(r.u32()));
        let volume = want!(r.volume());
        // no remap, no remix, fix the format, the rate, the channels: all as asked for anyway; do not move, change the rate
        let mut how = [false; 7];
        for h in &mut how {
            *h = want!(r.bool());
        }
        let (muted, ours) = (want!(r.bool()), want!(r.bool()));
        let props = keep(want!(r.props()));
        let (mut given, mut muted_given, mut raw) = (volume.iter().any(|v| *v != NORM), muted, false);
        if v >= 14 {
            given = want!(r.bool());
            want!(r.bool());
        }
        if v >= 15 {
            muted_given = want!(r.bool()) || muted;
            want!(r.bool());
            want!(r.bool());
        }
        if v >= 17 {
            want!(r.bool());
        }
        if v >= 18 {
            raw = want!(r.bool());
        }
        let formats = if v >= 21 { want!(formats(r)) } else { vec![] };
        if raw {
            return Err(err::NOTSUPPORTED);
        }
        let spec = if formats.is_empty() { Spec::new(format, channels, rate, &map) } else { formats.iter().find_map(|f| chosen(f, Spec::new(format, channels, rate, &map))) }.ok_or(err::INVALID)?;
        self.room_for_one(id)?;
        let output = self.sink(index, name)?;
        let wish = (index != DEFAULT || name.is_some_and(|n| !n.is_empty() && !n.starts_with('@'))).then(|| self.output(output).map(|o| o.name.clone())).flatten();
        let left = self.kept.program(&self.key(id, &props));
        let volume = if given && !volume.is_empty() { volume } else { vec![left.map_or(NORM, |l| l.0)] };
        let muted = if muted_given { muted } else { left.is_some_and(|l| l.1) };
        let card = Buffer::card_ms(&spec, target);
        let buffer = Buffer::settle(&spec, Buffer { most, target, before, least }, ours, card + AHEAD_MS);
        let mut play = Play::new(spec.clone(), buffer, held, volume, muted);
        let first = play.ask().unwrap_or(0);
        let c = self.clients.get_mut(&id).unwrap();
        let channel = c.channels;
        c.channels = c.channels.wrapping_add(1) & 0x7FFF_FFFF;
        let n = self.id();
        self.streams.insert(n, Stream { client: id, channel, output, wish, card, play, props, drains: vec![], marks: VecDeque::new(), gone: false });
        self.tell_all(news::SINK_INPUT | news::NEW, n);
        let o = self.output(output).ok_or(err::NOENTITY)?;
        t.u32(channel).u32(n).u32(first).u32(buffer.most).u32(buffer.target).u32(buffer.before).u32(buffer.least);
        t.sample_spec(spec.format as u8, spec.channels() as u8, spec.rate).channel_map(&spec.map).u32(o.id).string(Some(&o.name)).bool(false).usec((card + AHEAD_MS) as u64 * 1000);
        if v >= 21 {
            format_info(&spec, t);
        }
        Ok(())
    }

    fn create_record(&mut self, id: u32, r: &mut Reader, t: &mut Tags) -> Result<(), u32> {
        let v = self.version(id);
        let (format, channels, rate) = want!(r.sample_spec());
        let map = want!(r.channel_map()).to_vec();
        let (index, name) = (want!(r.u32()), want!(r.string()));
        let most = want!(r.u32());
        let held = want!(r.bool());
        let piece = want!(r.u32());
        for _ in 0..9 {
            // as for a playback stream; then peaks only, and count our own latency
            want!(r.bool());
        }
        let props = keep(want!(r.props()));
        let of = want!(r.u32());
        if v >= 14 {
            want!(r.bool());
        }
        if v >= 15 {
            want!(r.bool());
            want!(r.bool());
        }
        let (mut asked, mut volume, mut muted) = (vec![], vec![], false);
        if v >= 22 {
            asked = want!(formats(r));
            volume = want!(r.volume());
            muted = want!(r.bool());
            let given = want!(r.bool());
            let muted_given = want!(r.bool());
            want!(r.bool());
            if want!(r.bool()) {
                return Err(err::NOTSUPPORTED);
            }
            if !given {
                volume.clear();
            }
            muted &= muted_given;
        }
        let spec = if asked.is_empty() { Spec::new(format, channels, rate, &map) } else { asked.iter().find_map(|f| chosen(f, Spec::new(format, channels, rate, &map))) }.ok_or(err::INVALID)?;
        self.room_for_one(id)?;
        // the sound of one stream alone is given as all that its output plays
        let from = match self.streams.get(&of) {
            Some(s) if of != DEFAULT => Hears::Output(s.output),
            _ => self.source(index, name)?,
        };
        let wish = index != DEFAULT || name.is_some_and(|n| !n.is_empty() && !n.starts_with('@'));
        let file = self.clients[&id].peer.file.clone();
        let allowed = self.rules.iter().find(|r| !file.is_empty() && r.0 == file && r.1 == from.microphone()).map(|r| r.2);
        let (most, piece) = pieces(&spec, most, piece);
        let c = self.clients.get_mut(&id).unwrap();
        let channel = c.channels;
        c.channels = c.channels.wrapping_add(1) & 0x7FFF_FFFF;
        let n = self.id();
        let volume = vec![volume.first().copied().unwrap_or(NORM).min(LOUDEST); spec.channels()];
        self.records.insert(n, Record { client: id, channel, from, wish, spec: spec.clone(), rate: None, piece, most, held, volume, muted, allowed, file, props, waits: vec![], written: 0, sent: 0, changed: vec![] });
        self.tell_all(news::SOURCE_OUTPUT | news::NEW, n);
        let (index, name) = self.source_name(from);
        t.u32(channel).u32(n).u32(most).u32(piece).sample_spec(spec.format as u8, spec.channels() as u8, spec.rate).channel_map(&spec.map).u32(index).string(Some(&name)).bool(false).usec(10_000);
        if v >= 22 {
            format_info(&spec, t);
        }
        Ok(())
    }

    fn moved_record(&mut self, id: u32) {
        let Some(s) = self.records.get(&id) else { return };
        let (c, ch, most, piece) = (s.client, s.channel, s.most, s.piece);
        let (index, name) = self.source_name(s.from);
        self.tell(c, cmd::RECORD_STREAM_MOVED, |t| {
            t.u32(ch).u32(index).string(Some(&name)).bool(false).u32(most).u32(piece).usec(10_000);
        });
        self.tell_all(news::SOURCE_OUTPUT | news::CHANGE, id);
    }

    /// The name a program's volume is kept by.
    fn key(&self, client: u32, props: &Props) -> String {
        let c = &self.clients[&client];
        ["application.id", "application.process.binary", "application.name"].iter().find_map(|k| prop(props, k).or_else(|| prop(&c.props, k))).unwrap_or(&c.peer.file).to_string()
    }

    fn set_output(&mut self, id: u32, volume: [u32; 2], muted: bool) {
        let Some(o) = self.output_mut(id) else { return };
        o.set(volume, muted);
        let (name, volume) = (o.name.clone(), o.volume);
        self.kept.keep_output(&name, volume, muted);
        self.keep = true;
        self.tell_all(news::SINK | news::CHANGE, id);
    }

    /// `by`: the program that asks. A volume another gave it is the person's, and is kept for the next time; its own is not.
    fn set_stream(&mut self, id: u32, volume: Option<Vec<u32>>, muted: Option<bool>, by: Option<u32>) -> Result<(), &'static str> {
        let s = self.streams.get_mut(&id).filter(|s| !s.gone).ok_or("no such stream")?;
        let (v, m) = (volume.unwrap_or_else(|| s.play.volume.clone()), muted.unwrap_or(s.play.muted));
        s.play.set_volume(v, m);
        let s = &self.streams[&id];
        if by != Some(s.client) {
            let (k, v, m) = (self.key(s.client, &s.props), s.play.volume.iter().copied().max().unwrap_or(NORM), s.play.muted);
            self.kept.keep_program(&k, v, m);
            self.keep = true;
        }
        self.tell_all(news::SINK_INPUT | news::CHANGE, id);
        Ok(())
    }

    fn choose(&mut self, id: u32) {
        let Some(name) = self.output(id).map(|o| o.name.clone()) else { return };
        if name != NOTHING {
            self.kept.choose(&name);
            self.keep = true;
        }
        // those put elsewhere by hand stay there
        self.places();
    }

    fn move_stream(&mut self, id: u32, to: Option<u32>) -> Result<(), &'static str> {
        let used = self.in_use();
        let wish = to.filter(|t| *t != used).and_then(|t| self.output(t)).map(|o| o.name.clone());
        self.streams.get_mut(&id).filter(|s| !s.gone).ok_or("no such stream")?.wish = wish;
        self.places();
        Ok(())
    }

    // ---- modules: one kind, an output that is a pipe ----

    fn load(&mut self, name: &str, args: &str) -> Result<u32, u32> {
        if name != "module-pipe-sink" {
            return Err(err::NOENTITY);
        }
        if self.modules.len() >= 8 {
            return Err(err::TOOLARGE);
        }
        let args = arguments(args).ok_or(err::INVALID)?;
        let get = |k: &str| args.iter().find(|a| a.0 == k).map(|a| a.1.as_str());
        let sink = get("sink_name").unwrap_or("fifo_output").to_string();
        let file = get("file").ok_or(err::INVALID)?.to_string();
        let number = |k: &str, d: u32| get(k).map_or(Some(d), |v| v.parse().ok());
        let format = Format::named(get("format").unwrap_or("s16le")).ok_or(err::INVALID)?;
        let channels = number("channels", 2).filter(|c| (1..=32).contains(c)).ok_or(err::INVALID)? as u8;
        let spec = Spec::new(format as u8, channels, number("rate", RATE).ok_or(err::INVALID)?, &usual(channels)).ok_or(err::INVALID)?;
        let good = !sink.is_empty() && sink.len() <= 128 && sink.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b));
        if !good || !(8000..=192_000).contains(&spec.rate) || self.outputs.iter().any(|o| o.name == sink) {
            return Err(err::INVALID);
        }
        let props = arguments(get("sink_properties").unwrap_or("")).unwrap_or_default();
        let words = props.iter().find(|p| p.0 == "device.description").map_or(sink.clone(), |p| p.1.clone());
        if !self.host.make_pipe(&file) {
            return Err(err::MODINITFAILED);
        }
        let rate = spec.rate;
        let output = self.add_output(&sink, words, Way::Pipe { file, spec }, rate, -1);
        let id = self.id();
        let said = args.iter().map(|(k, v)| format!("{k}={v:?}")).collect::<Vec<_>>().join(" ");
        self.modules.push(Module { id, name: name.into(), args: said, output });
        self.tell_all(news::MODULE | news::NEW, id);
        self.places();
        Ok(id)
    }

    // ---- what there is, told ----

    fn sink_info(&self, o: &Output, v: u32, t: &mut Tags) {
        let owner = self.modules.iter().find(|m| m.output == o.id).map_or(DEFAULT, |m| m.id);
        let mut p = vec![("device.description", o.words.clone()), ("device.class", "sound".into()), ("node.name", o.name.clone())];
        if let Way::Card { card, device } = o.way {
            p.extend([("device.api", "alsa".into()), ("alsa.card", card.to_string()), ("alsa.device", device.to_string())]);
        }
        t.u32(o.id).string(Some(&o.name)).string(Some(&o.words)).sample_spec(Format::S16Le as u8, 2, o.rate).channel_map(&[1, 2]).u32(owner).volume(&o.volume).bool(o.muted);
        // LATENCY, DECIBEL_VOLUME, and HARDWARE for a card
        let flags = 0x22 | if matches!(o.way, Way::Card { .. }) { 4 } else { 0 };
        t.u32(o.monitor).string(Some(&format!("{}.monitor", o.name))).usec(o.latency(self.now)).string(Some("phai-mixer")).u32(flags);
        t.props(&p).usec((CARD_MS + AHEAD_MS) as u64 * 1000);
        if v >= 15 {
            t.volume_one(NORM).u32(if o.playing { 0 } else { 2 }).u32(NORM + 1).u32(DEFAULT);
        }
        if v >= 16 {
            t.u32(0).string(None);
        }
        if v >= 21 {
            t.u8(1).format(1, &[("", ""); 0]);
        }
    }

    fn source_info(&self, h: Hears, v: u32, t: &mut Tags) {
        let (index, name) = self.source_name(h);
        let (words, rate, of, playing) = match h {
            Hears::Input(i) => (self.inputs.iter().find(|x| x.id == i).map(|x| x.words.clone()).unwrap_or_default(), RATE, None, self.allowed(i)),
            Hears::Output(o) => match self.output(o) {
                Some(o) => (format!("เสียงที่กำลังเล่นของ {}", o.words), o.rate, Some((o.id, o.name.as_str())), o.playing),
                None => return,
            },
        };
        let flags = 0x22 | if of.is_none() { 4 } else { 0 };
        t.u32(index).string(Some(&name)).string(Some(&words)).sample_spec(Format::S16Le as u8, 2, rate).channel_map(&[1, 2]).u32(DEFAULT).volume(&[NORM; 2]).bool(false);
        t.u32(of.map_or(DEFAULT, |o| o.0)).string(of.map(|o| o.1)).usec(0).string(Some("phai-mixer")).u32(flags);
        t.props(&[("device.description", words.as_str()), ("device.class", if of.is_some() { "monitor" } else { "sound" }), ("node.name", &name)]).usec(10_000);
        if v >= 15 {
            t.volume_one(NORM).u32(if playing { 0 } else { 2 }).u32(NORM + 1).u32(DEFAULT);
        }
        if v >= 16 {
            t.u32(0).string(None);
        }
        if v >= 22 {
            t.u8(1).format(1, &[("", ""); 0]);
        }
    }

    fn client_info(&self, n: u32, c: &Client, t: &mut Tags) {
        t.u32(n).string(Some(prop(&c.props, "application.name").unwrap_or(""))).u32(DEFAULT).string(Some("phai-mixer")).props(&c.props);
    }

    fn stream_info(&self, n: u32, s: &Stream, v: u32, t: &mut Tags) {
        let us = |b: usize| b as u64 / s.play.spec.frame() as u64 * 1_000_000 / s.play.spec.rate as u64;
        let spec = &s.play.spec;
        t.u32(n).string(Some(prop(&s.props, "media.name").unwrap_or("playback"))).u32(DEFAULT).u32(s.client).u32(s.output);
        t.sample_spec(spec.format as u8, spec.channels() as u8, spec.rate).channel_map(&spec.map).volume(&s.play.volume);
        t.usec(us(s.play.holds())).usec(self.output(s.output).map_or(0, |o| o.latency(self.now))).string(Some("sinc")).string(Some("phai-mixer")).bool(s.play.muted);
        // its program's own first: who it is, for a volume mixer
        let mut p = s.props.clone();
        if let Some(c) = self.clients.get(&s.client) {
            update(&mut p, 1, c.props.clone());
        }
        t.props(&p);
        if v >= 19 {
            t.bool(s.play.held);
        }
        if v >= 20 {
            t.bool(true).bool(true);
        }
        if v >= 21 {
            format_info(spec, t);
        }
    }

    fn record_info(&self, n: u32, s: &Record, v: u32, t: &mut Tags) {
        t.u32(n).string(Some(prop(&s.props, "media.name").unwrap_or("record"))).u32(DEFAULT).u32(s.client).u32(self.source_name(s.from).0);
        t.sample_spec(s.spec.format as u8, s.spec.channels() as u8, s.spec.rate).channel_map(&s.spec.map).usec(0).usec(10_000).string(Some("sinc")).string(Some("phai-mixer"));
        let mut p = s.props.clone();
        if let Some(c) = self.clients.get(&s.client) {
            update(&mut p, 1, c.props.clone());
        }
        t.props(&p);
        if v >= 19 {
            t.bool(s.held);
        }
        if v >= 22 {
            t.volume(&s.volume).bool(s.muted).bool(true).bool(true);
            format_info(&s.spec, t);
        }
    }

    // ---- the control way ----

    pub fn state(&self) -> control::State {
        let used = self.in_use();
        let who = |c: u32, p: &Props| {
            let c = self.clients.get(&c);
            prop(p, "application.name").or_else(|| prop(&c?.props, "application.name")).map(String::from).or_else(|| c.map(|c| c.peer.file.clone())).unwrap_or_default()
        };
        let name = |o: u32| self.output(o).map(|o| o.name.clone()).unwrap_or_default();
        control::State {
            outputs: self.outputs.iter().map(|o| control::Output { name: o.name.clone(), words: o.words.clone(), volume: o.percent(), muted: o.muted, in_use: o.id == used, playing: o.playing, gaps: o.gaps }).collect(),
            streams: self
                .streams
                .iter()
                .filter(|s| !s.1.gone)
                .map(|(id, s)| control::Stream { id: *id, program: who(s.client, &s.props), words: prop(&s.props, "media.name").unwrap_or("").into(), output: name(s.output), volume: percent(s.play.volume.iter().copied().max().unwrap_or(NORM)), muted: s.play.muted, held: s.play.held })
                .collect(),
            listeners: self.records.iter().map(|(id, r)| control::Listener { id: *id, program: who(r.client, &r.props), file: r.file.clone(), input: self.source_name(r.from).1, allowed: r.allowed }).collect(),
        }
    }

    /// What was asked on the control way, by root or by a program of the person's.
    pub fn control(&mut self, w: &Want, root: bool) -> String {
        let find = |s: &Server, n: &str| s.outputs.iter().find(|o| o.name == n).map(|o| o.id).ok_or("no such output");
        let r = match w {
            Want::State | Want::Watch => return self.state().line(),
            Want::Volume { of: Of::Stream(n), percent } => self.set_stream(*n, Some(vec![of_percent(*percent)]), None, None),
            Want::Mute { of: Of::Stream(n), on } => self.set_stream(*n, None, Some(*on), None),
            Want::Volume { of, percent } => self.whose(of).map(|n| {
                let o = self.output(n).unwrap();
                // one side quieter than the other stays so
                let (top, to) = (o.volume[0].max(o.volume[1]), of_percent(*percent));
                let v = if top == 0 { [to; 2] } else { o.volume.map(|v| (v as u64 * to as u64 / top as u64) as u32) };
                let m = o.muted;
                self.set_output(n, v, m);
            }),
            Want::Mute { of, on } => self.whose(of).map(|n| {
                let v = self.output(n).unwrap().volume;
                self.set_output(n, v, *on);
            }),
            Want::Output(n) => find(self, n).map(|n| self.choose(n)),
            Want::Move { stream, output } => match output.as_ref().map(|o| find(self, o)).transpose() {
                Ok(o) => self.move_stream(*stream, o),
                Err(e) => Err(e),
            },
            Want::Listen { .. } if !root => Err("only the desktop may allow a program to listen"),
            Want::Listen { id, allow } => match self.records.get(id).map(|r| (r.file.clone(), r.from.microphone())) {
                None => Err("no such listener"),
                Some((file, mic)) => {
                    if !file.is_empty() {
                        self.rules.retain(|r| r.0 != file || r.1 != mic);
                        self.rules.push((file.clone(), mic, *allow));
                    }
                    self.records.iter_mut().filter(|(n, r)| *n == id || !file.is_empty() && r.file == file && r.from.microphone() == mic).for_each(|(_, r)| r.allowed = Some(*allow));
                    self.tell_all(news::SOURCE_OUTPUT | news::CHANGE, *id);
                    Ok(())
                }
            },
        };
        control::answer(r)
    }

    fn whose(&self, of: &Of) -> Result<u32, &'static str> {
        match of {
            Of::Output(n) => self.outputs.iter().find(|o| o.name == *n).map(|o| o.id).ok_or("no such output"),
            _ => Ok(self.in_use()),
        }
    }

    /// Volumes WirePlumber kept, for outputs this program has none for yet.
    pub fn take_over(&mut self, kept: &str) {
        for o in &mut self.outputs {
            if self.kept.output(&o.name).is_none() {
                let v = volume_of(phai_sound::mix::left_at(kept, &o.name));
                if v > 0 {
                    o.set([v; 2], false);
                }
            }
        }
    }
}

/// The buffer of a stream that records: the most it holds, and the piece sent at a time (25 ms unless asked for).
fn pieces(spec: &Spec, most: u32, piece: u32) -> (u32, u32) {
    let f = spec.frame() as u32;
    let ms = |n: u64| ((spec.rate as u64 * n / 1000).max(1) * f as u64).min(1 << 20) as u32 / f * f;
    let whole = |v: u32| (v / f).max(1) * f;
    let most = whole(most.min(crate::play::MOST));
    let piece = if piece == DEFAULT || piece == 0 { ms(25) } else { whole(piece.clamp(ms(5), ms(500))) };
    (most.max(piece), piece)
}

fn module_info(m: &Module, v: u32, t: &mut Tags) {
    t.u32(m.id).string(Some(&m.name)).string(Some(&m.args)).u32(0);
    if v < 15 {
        t.bool(false);
    } else {
        t.props(&[("module.description", "an output that is a pipe")]);
    }
}

fn names<'a>(r: &mut Reader<'a>) -> Option<Vec<&'a str>> {
    let mut v = Vec::new();
    while let Some(n) = r.string()? {
        v.push(n);
    }
    Some(v)
}

type Offered<'a> = (u8, Vec<(&'a str, &'a str)>);

fn formats<'a>(r: &mut Reader<'a>) -> Option<Vec<Offered<'a>>> {
    (0..r.u8()?).map(|_| r.format()).collect()
}

/// A format offered made a spec: PCM only; what it leaves open is `given`'s, or the usual.
fn chosen(f: &Offered, given: Option<Spec>) -> Option<Spec> {
    if f.0 != 1 {
        return None;
    }
    let get = |k: &str| {
        let v = phai_json::parse(f.1.iter().find(|p| p.0 == k)?.1).ok()?;
        // a list of those it takes: the first
        Some(match v.as_array() {
            Some(l) => l.first()?.clone(),
            None => v,
        })
    };
    let format = match get("format.sample_format") {
        Some(v) => Format::named(v.as_str()?)?,
        None => given.as_ref().map_or(Format::F32Le, |g| g.format),
    };
    let rate = match get("format.rate") {
        Some(v) => match v.as_u64() {
            Some(n) => u32::try_from(n).ok()?,
            // any between two: ours, if it may be
            None => RATE.clamp(v.get("min")?.as_u64()?.min(1 << 30) as u32, v.get("max")?.as_u64()?.min(1 << 30) as u32 + 1),
        },
        None => given.as_ref().map_or(RATE, |g| g.rate),
    };
    let channels = match get("format.channels") {
        Some(v) => u8::try_from(v.as_u64()?).ok()?,
        None => given.as_ref().map_or(2, |g| g.channels() as u8),
    };
    if !(1..=32).contains(&channels) {
        return None;
    }
    let map = match get("format.channel_map") {
        Some(v) => v.as_str()?.split(',').map(position).collect::<Option<Vec<u8>>>().filter(|m| m.len() == channels as usize).unwrap_or_else(|| usual(channels)),
        None => usual(channels),
    };
    Spec::new(format as u8, channels, rate, &map)
}

fn format_info(s: &Spec, t: &mut Tags) {
    let map = s.map.iter().map(|p| position_name(*p)).collect::<Vec<_>>().join(",");
    t.format(1, &[("format.sample_format", format!("\"{}\"", s.format.name())), ("format.rate", s.rate.to_string()), ("format.channels", s.channels().to_string()), ("format.channel_map", format!("\"{map}\""))]);
}

/// A module's arguments: `key=value`, a value in quotes when it holds spaces.
fn arguments(s: &str) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut c = s.chars().peekable();
    loop {
        while c.peek().is_some_and(|c| c.is_whitespace()) {
            c.next();
        }
        if c.peek().is_none() {
            return Some(out);
        }
        let mut k = String::new();
        loop {
            match c.next()? {
                '=' => break,
                x if x.is_whitespace() => return None,
                x => k.push(x),
            }
        }
        let mut v = String::new();
        match c.peek() {
            Some(q @ ('"' | '\'')) => {
                let q = *q;
                c.next();
                loop {
                    match c.next()? {
                        '\\' => v.push(c.next()?),
                        x if x == q => break,
                        x => v.push(x),
                    }
                }
            }
            _ => {
                while let Some(x) = c.next_if(|c| !c.is_whitespace()) {
                    v.push(x);
                }
            }
        }
        out.push((k, v));
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
