//! The server on the machine: its two sockets, the cards, the pipes and the clock, in one loop that sleeps until a program
//! speaks or an output wants its next piece.
//!
//! What if:
//! - another program holds the card: it is tried again ten times a second; past two seconds the sound goes on unheard, by the
//!   clock, so that no player stands still;
//! - the machine was busy and the card ran dry: from then on 10 ms more waits in the card at the least, up to three quarters of what
//!   it holds; a minute without a gap takes 10 ms off again;
//! - the card is pulled out while it plays: the cards are read again and the streams go where [`crate::server`] puts them;
//! - nobody reads the pipe: what was for it is dropped, in whole frames;
//! - a program is late: nothing is mixed without it until the card has 15 ms left, then the others go on alone;
//! - too many programs, or no more files to open: the door rests a second.

use crate::control::{Want, LINE};
use crate::kept::Kept;
use crate::sample::{s16, Spec};
use crate::server::{Host, Peer, Server, Way, RATE};
use phai_sound::alsa::{In, Moved, Out};
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod c {
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct PollFd {
        pub fd: i32,
        pub events: i16,
        pub got: i16,
    }
    extern "C" {
        pub fn poll(fds: *mut PollFd, n: usize, ms: i32) -> i32;
        pub fn umask(mask: u32) -> u32;
        pub fn mkfifo(path: *const std::ffi::c_char, mode: u32) -> i32;
        pub fn prctl(what: i32, ...) -> i32;
        pub fn geteuid() -> u32;
    }
    pub const IN: i16 = 1;
    pub const OUT: i16 = 4;
    /// ERR, HUP and NVAL: told whether asked for or not.
    pub const OVER: i16 = 8 | 16 | 32;
    pub const PR_SET_DUMPABLE: i32 = 4;
    // the same on x86_64 and aarch64 but O_NOFOLLOW
    pub const O_NONBLOCK: i32 = 0o4000;
    pub const O_NOFOLLOW: i32 = if cfg!(target_arch = "aarch64") { 0o100000 } else { 0o400000 };
}

/// Sleeps until one of `fds` is ready, a signal, or `ms`.
fn wait(fds: &mut [c::PollFd], ms: i32) {
    // SAFETY: the kernel writes only the `got` of the entries given.
    if unsafe { c::poll(fds.as_mut_ptr(), fds.len(), ms) } < 0 {
        fds.iter_mut().for_each(|f| f.got = 0);
    }
}

/// What is mixed at a time, and how long a card is quiet before it is given back.
const PIECE_MS: u32 = 10;
/// What the card has left when a late program is waited for no more.
const LAST_MS: u32 = 15;
const QUIET: Duration = Duration::from_secs(5);
const CONTROLS: usize = 32;

struct Pipes(PathBuf);

impl Pipes {
    /// Only a plain name directly in the runtime folder, and only a FIFO.
    fn good(&self, file: &str) -> bool {
        let p = Path::new(file);
        p.parent() == Some(&self.0) && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.len() <= 100 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)))
    }
}

fn fifo(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_fifo())
}

impl Host for Pipes {
    fn make_pipe(&mut self, file: &str) -> bool {
        if !self.good(file) {
            return false;
        }
        if fifo(Path::new(file)) {
            // left by one that was killed
            let _ = std::fs::remove_file(file);
        }
        let Ok(path) = std::ffi::CString::new(file) else { return false };
        // SAFETY: a C string that lives through the call; it fails when anything of that name is there.
        unsafe { c::mkfifo(path.as_ptr(), 0o600) == 0 }
    }
    fn remove_pipe(&mut self, file: &str) {
        if self.good(file) && fifo(Path::new(file)) {
            let _ = std::fs::remove_file(file);
        }
    }
}

enum Sink {
    Closed,
    /// `true`: it was given sound and has not run dry since.
    Card(Out, bool),
    /// By the machine's clock: a pipe (while somebody reads it), or nowhere.
    Clock { since: Instant, done: u64, pipe: Option<File> },
}

/// One output while it is in use.
struct Way1 {
    id: u32,
    sink: Sink,
    rate: u32,
    /// Frames kept in the card; what gaps taught, and since when none came.
    target: u32,
    least: u32,
    calm: Instant,
    /// Mixed, and not taken by the card yet.
    waits: Vec<i16>,
    quiet: Option<Instant>,
    /// When it wants its next piece; `short`: as soon as a program sends what it is late with.
    due: Instant,
    short: bool,
    /// Since when it could not be opened, and when it was tried last.
    busy: Option<Instant>,
    tried: Option<Instant>,
}

impl Way1 {
    fn piece(&self) -> u32 {
        self.rate * PIECE_MS / 1000
    }

    /// Opened if it is to be, or can be now.
    fn ready(&mut self, s: &mut Server, way: &Way, now: Instant) {
        let clock = |since| Sink::Clock { since, done: 0, pipe: None };
        match way {
            Way::Card { card, device } if !matches!(self.sink, Sink::Card(..)) => {
                if self.tried.is_some_and(|t| now - t < Duration::from_millis(100)) {
                    return;
                }
                self.tried = Some(now);
                match Out::open(*card, *device, RATE) {
                    Ok(o) => {
                        self.rate = o.rate();
                        self.sink = Sink::Card(o, false);
                        self.busy = None;
                        s.opened(self.id, self.rate);
                    }
                    Err(e) => {
                        if self.busy.is_none() {
                            eprintln!("phai-mixer: card {card} device {device} cannot be opened yet: {e}");
                        }
                        let since = *self.busy.get_or_insert(now);
                        if matches!(self.sink, Sink::Closed) && now - since > Duration::from_secs(2) {
                            self.sink = clock(now);
                            s.opened(self.id, self.rate);
                        }
                    }
                }
            }
            Way::Card { .. } => {}
            _ if matches!(self.sink, Sink::Closed) => {
                self.sink = clock(now);
                s.opened(self.id, self.rate);
            }
            _ => {}
        }
    }

    /// Fills it up to its target if a piece is due; how long until the next is. An error: the card is gone.
    fn step(&mut self, s: &mut Server, way: &Way, now: Instant, frames: &mut Vec<[f32; 2]>) -> io::Result<Duration> {
        let piece = self.piece();
        if self.least > 0 && now - self.calm > Duration::from_secs(60) {
            (self.least, self.calm) = (self.least.saturating_sub(piece), now);
        }
        // a card holds no more than it can, and is not filled to the brim; what goes by the clock runs dry of nothing
        let most = match &self.sink {
            Sink::Card(o, _) if o.buffer() > 0 => (o.buffer() * 3 / 4).max(2 * piece),
            Sink::Card(..) => self.rate / 8,
            _ => 2 * piece,
        };
        self.target = (self.rate * s.card_ms(self.id) / 1000).max(self.least).min(most);
        let left = match &mut self.sink {
            Sink::Closed => return Ok(Duration::from_millis(100)),
            Sink::Card(o, running) => match o.left()? {
                Some(n) => n,
                None => {
                    if std::mem::take(running) {
                        s.broken(self.id);
                        self.target = (self.target + piece).min(most);
                        (self.least, self.calm) = (self.target, now);
                        if s.say {
                            eprintln!("phai-mixer: {:.3}: output {} ran dry; {} frames wait in it from now on", s.now as f64 / 1e6, self.id, self.target);
                        }
                    }
                    0
                }
            },
            Sink::Clock { since, done, .. } => {
                let heard = ((now - *since).as_micros() * self.rate as u128 / 1_000_000) as u64;
                // the machine slept, or this program did not run: no use in catching up
                if heard > *done + self.rate as u64 {
                    *done = heard;
                }
                done.saturating_sub(heard) as u32
            }
        };
        let holds = left + self.waits.len() as u32 / 2;
        s.heard(self.id, holds);
        let next = |holds: u32| Duration::from_micros((holds.saturating_sub(self.target - piece) as u64 * 1_000_000 / self.rate as u64).max(2000));
        if holds + piece > self.target && self.waits.is_empty() {
            return Ok(next(holds));
        }
        let mut n = self.target.saturating_sub(holds) as usize;
        let last = self.rate * LAST_MS / 1000;
        let has = s.has(self.id);
        if has < n {
            let some = has >= piece as usize / 2;
            self.short = some || holds > last;
            if self.short && !some && self.waits.is_empty() {
                return Ok(Duration::from_micros((holds - last) as u64 * 1_000_000 / self.rate as u64));
            }
            // too late: a piece goes without it
            n = if self.short { has } else { n.min(piece as usize) };
        }
        frames.clear();
        frames.resize(n, [0.0; 2]);
        s.mix(self.id, frames);
        match &mut self.sink {
            Sink::Card(o, running) => {
                self.waits.extend(frames.iter().flatten().map(|v| s16(*v)));
                for _ in 0..8 {
                    if self.waits.is_empty() {
                        break;
                    }
                    match o.write(&mut self.waits)? {
                        Moved::Frames(0) => break,
                        Moved::Frames(n) => {
                            *running = true;
                            self.waits.drain(..2 * n);
                        }
                        // ready again: given once more
                        Moved::Broken => {}
                    }
                }
            }
            Sink::Clock { done, pipe, .. } => {
                *done += frames.len() as u64;
                if let Way::Pipe { file, spec } = way {
                    to_pipe(pipe, file, spec, frames);
                }
            }
            Sink::Closed => {}
        }
        let holds = holds + n as u32;
        s.heard(self.id, holds);
        // still less than there is to be: again as soon as more comes, or before the last is played
        Ok(if self.short { Duration::from_micros((holds.saturating_sub(last) as u64 * 1_000_000 / self.rate as u64).max(2000)) } else { next(holds) })
    }
}

/// A FIFO holds 64 KB; pieces of at most 4096 bytes go in whole or not at all.
fn to_pipe(pipe: &mut Option<File>, file: &str, spec: &Spec, frames: &[[f32; 2]]) {
    if pipe.is_none() {
        // nobody reads it: ENXIO
        *pipe = File::options().write(true).custom_flags(c::O_NONBLOCK | c::O_NOFOLLOW).open(file).ok().filter(|f| f.metadata().is_ok_and(|m| m.file_type().is_fifo()));
    }
    let Some(p) = pipe else { return };
    let mut b = Vec::new();
    spec.write(frames, &mut b);
    for b in b.chunks(4096 / spec.frame() * spec.frame()) {
        match p.write(b) {
            Ok(_) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(_) => {
                *pipe = None;
                return;
            }
        }
    }
}

/// A microphone somebody hears; `None`: not allowed, or not to be opened, and silence is given by the clock.
struct Ear {
    id: u32,
    mic: Option<In>,
    since: Instant,
    done: u64,
    tried: Option<Instant>,
    /// When the microphone last gave anything: one that gives nothing is silence, no program waits for it for ever.
    gave: Instant,
}

/// A microphone open this long with nothing from it.
const DUMB: Duration = Duration::from_millis(200);

impl Ear {
    fn step(&mut self, s: &mut Server, now: Instant) {
        let Some(i) = s.inputs.iter().find(|i| i.id == self.id).cloned() else { return };
        if !s.allowed(self.id) {
            self.mic = None;
        } else if self.mic.is_none() && self.tried.is_none_or(|t| now - t > Duration::from_millis(500)) {
            (self.tried, self.gave) = (Some(now), now);
            self.mic = In::open(i.card, i.device, RATE).inspect_err(|e| eprintln!("phai-mixer: the microphone cannot be opened: {e}")).ok();
        }
        if let Some(m) = &mut self.mic {
            let ch = m.channels() as usize;
            let mut b = vec![0i16; 2048 * ch];
            for _ in 0..16 {
                match m.read(&mut b) {
                    Ok(Moved::Frames(0)) | Ok(Moved::Broken) if now - self.gave > DUMB => break,
                    Ok(Moved::Frames(0)) | Ok(Moved::Broken) => return,
                    Ok(Moved::Frames(n)) => {
                        self.gave = now;
                        let f: Vec<[f32; 2]> = b[..n * ch].chunks_exact(ch).map(|c| [c[0], c[ch.min(2) - 1]].map(|v| v as f32 / 32768.0)).collect();
                        s.microphone(self.id, &f, m.rate());
                    }
                    Err(_) => {
                        self.mic = None;
                        return;
                    }
                }
            }
            if now - self.gave <= DUMB {
                return;
            }
        }
        let due = ((now - self.since).as_micros() * RATE as u128 / 1_000_000) as u64;
        let n = (due - self.done).min(RATE as u64 / 10);
        self.done = due;
        s.microphone(self.id, &vec![[0.0; 2]; n as usize], RATE);
    }
}

/// One at the control socket.
struct Asker {
    s: UnixStream,
    root: bool,
    watches: bool,
    /// The state it saw is not the state there is.
    behind: bool,
    line: Vec<u8>,
    out: Vec<u8>,
}

impl Asker {
    /// `false`: it is gone, or says what cannot be read.
    fn hear(&mut self, server: &mut Server) -> bool {
        let mut b = [0u8; LINE];
        match self.s.read(&mut b) {
            Ok(0) => return false,
            Ok(n) => self.line.extend_from_slice(&b[..n]),
            Err(e) => return matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
        }
        while let Some(at) = self.line.iter().position(|b| *b == b'\n') {
            let l: Vec<u8> = self.line.drain(..=at).collect();
            let Some(w) = std::str::from_utf8(&l).ok().and_then(Want::parse) else {
                self.out.extend_from_slice(crate::control::answer(Err("not understood")).as_bytes());
                continue;
            };
            self.watches |= w == Want::Watch;
            self.out.extend_from_slice(server.control(&w, self.root).as_bytes());
        }
        self.line.len() < LINE && self.out.len() < 1 << 20
    }
    fn say(&mut self) -> bool {
        while !self.out.is_empty() {
            match self.s.write(&self.out) {
                Ok(0) => return false,
                Ok(n) => drop(self.out.drain(..n)),
                Err(e) => return matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
            }
        }
        true
    }
}

/// A socket of ours in `dir`; one that a living program answers at is not taken from it.
fn door(p: &Path) -> io::Result<UnixListener> {
    match UnixStream::connect(p) {
        Ok(_) => return Err(io::Error::new(ErrorKind::AddrInUse, "a sound server already answers there")),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => std::fs::remove_file(p)?,
    }
    let l = UnixListener::bind(p)?;
    l.set_nonblocking(true)?;
    Ok(l)
}

fn save(file: &Path, text: &str) -> io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(file.parent().unwrap_or(Path::new("/")))?;
    let new = file.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(new, file)
}

/// A file of settings, never read past a megabyte.
fn read(p: &Path) -> Option<String> {
    let mut b = Vec::new();
    File::open(p).ok()?.take(1 << 20).read_to_end(&mut b).ok()?;
    String::from_utf8(b).ok()
}

/// Where the state of the person's programs is.
pub fn state_folder() -> Option<PathBuf> {
    let full = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    full("XDG_STATE_HOME").or_else(|| Some(full("HOME")?.join(".local/state")))
}

/// The server, until it is told to end (SIGTERM).
pub fn serve(run: &Path) -> io::Result<()> {
    // SAFETY: three calls that take numbers and only change this process: what it makes is its person's alone, and no other
    // program of theirs may look into it for sound it was not allowed to hear.
    let me = unsafe {
        c::umask(0o077);
        c::prctl(c::PR_SET_DUMPABLE, 0usize, 0usize, 0usize, 0usize);
        c::geteuid()
    };
    phai_sys::signal::catch_term();
    let ours = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.uid() == me && m.mode() & 0o022 == 0);
    if !ours(run) {
        return Err(io::Error::new(ErrorKind::PermissionDenied, "XDG_RUNTIME_DIR is not a folder of this person's alone"));
    }
    let pulse = run.join("pulse");
    match std::fs::DirBuilder::new().mode(0o700).create(&pulse) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
        _ if !ours(&pulse) => return Err(io::Error::new(ErrorKind::PermissionDenied, "its pulse is not a folder of this person's alone")),
        _ => {}
    }
    let (native, steer) = (pulse.join("native"), run.join("phai-mixer"));
    let doors = [door(&native)?, door(&steer)?];

    let state = state_folder();
    let file = state.as_ref().map(|s| s.join("phai-mixer/kept"));
    let kept = file.as_ref().and_then(|f| read(f));
    let mut s = Server::new(Box::new(Pipes(run.into())), kept.as_deref().map(Kept::parse).unwrap_or_default());
    s.user = std::env::var("USER").unwrap_or_default();
    s.machine = read(Path::new("/proc/sys/kernel/hostname")).unwrap_or_default().trim().into();
    s.say = std::env::var_os("PHAI_MIXER_SAY").is_some();
    let cards = |s: &mut Server| s.cards(&read(Path::new("/proc/asound/pcm")).unwrap_or_default());
    cards(&mut s);
    if let (None, Some(d)) = (kept, state) {
        if let Some(w) = read(&d.join("wireplumber/stream-properties")) {
            s.take_over(&w);
        }
    }

    let begun = Instant::now();
    let mut programs: Vec<(u32, UnixStream)> = Vec::new();
    let mut askers: Vec<Asker> = Vec::new();
    let mut ways: Vec<Way1> = Vec::new();
    let mut ears: Vec<Ear> = Vec::new();
    let (mut looked, mut told, mut unsaved, mut rests) = (begun, begun - Duration::from_secs(1), None::<Instant>, None::<Instant>);
    let (mut fds, mut frames, mut buf) = (Vec::<c::PollFd>::new(), Vec::new(), vec![0u8; 64 << 10]);
    let (mut last, mut telling) = (begun, (begun, 0u32));
    let (mut goes, mut busy) = (0u64, Duration::ZERO);
    while !phai_sys::signal::term_asked() {
        let now = Instant::now();
        s.now = (now - begun).as_micros() as u64;
        let day = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        s.day = (day.as_secs() as u32, day.subsec_micros());
        let mut sleep: Option<Duration> = None;
        let mut by = |d: Duration| sleep = Some(sleep.map_or(d, |s: Duration| s.min(d)));

        // the outputs
        if ways.iter().any(|w| w.quiet.is_none()) && now - looked > Duration::from_secs(2) {
            looked = now;
            cards(&mut s);
        }
        let went = std::mem::replace(&mut last, now);
        ways.retain(|w| s.output(w.id).is_some());
        let all: Vec<(u32, u32, Way)> = s.outputs.iter().map(|o| (o.id, o.rate, o.way.clone())).collect();
        let mut lost = false;
        for (id, rate, way) in all {
            let on = s.active(id);
            let i = match ways.iter().position(|w| w.id == id) {
                Some(i) => i,
                None if on => {
                    ways.push(Way1 { id, sink: Sink::Closed, rate, target: 0, least: 0, calm: now, waits: vec![], quiet: None, due: now, short: false, busy: None, tried: None });
                    ways.len() - 1
                }
                None => continue,
            };
            let w = &mut ways[i];
            if s.say && matches!(w.sink, Sink::Card(_, true)) && now - went > Duration::from_millis(30) {
                eprintln!("phai-mixer: {:.3}: {:.0} ms since the last go", s.now as f64 / 1e6, (now - went).as_secs_f64() * 1e3);
            }
            w.quiet = if on { None } else { w.quiet.or(Some(now)) };
            if w.quiet.is_some_and(|q| now - q > QUIET || matches!(w.sink, Sink::Closed)) {
                // given back; what its gaps taught is kept
                if !matches!(w.sink, Sink::Closed) {
                    w.sink = Sink::Closed;
                    w.waits.clear();
                    s.stopped(id);
                }
                w.busy = None;
                continue;
            }
            if w.due > now && !w.short && !matches!(w.sink, Sink::Closed) {
                by(w.due - now);
                continue;
            }
            w.short = false;
            w.ready(&mut s, &way, now);
            match w.step(&mut s, &way, now, &mut frames) {
                Ok(d) => {
                    w.due = now + d;
                    by(d);
                }
                Err(e) => {
                    eprintln!("phai-mixer: the card stopped: {e}");
                    (w.sink, w.tried, w.short) = (Sink::Closed, Some(now), false);
                    w.waits.clear();
                    s.stopped(id);
                    lost = true;
                    by(Duration::from_millis(100));
                }
            }
        }
        if lost {
            looked = now;
            cards(&mut s);
        }

        // the microphones
        let heard: Vec<u32> = s.inputs.iter().map(|i| i.id).filter(|i| s.listened(*i)).collect();
        ears.retain(|e| heard.contains(&e.id));
        for id in heard {
            if !ears.iter().any(|e| e.id == id) {
                ears.push(Ear { id, mic: None, since: now, done: 0, tried: None, gave: now });
            }
            ears.iter_mut().filter(|e| e.id == id).for_each(|e| e.step(&mut s, now));
            by(Duration::from_millis(PIECE_MS as u64));
        }

        // those who watch
        if s.changed {
            s.changed = false;
            askers.iter_mut().for_each(|a| a.behind = a.watches);
        }
        if askers.iter().any(|a| a.behind) {
            let since = now - told;
            if since >= Duration::from_millis(50) {
                told = now;
                let l = s.state().line();
                for a in askers.iter_mut().filter(|a| a.behind && a.out.is_empty()) {
                    a.out.extend_from_slice(l.as_bytes());
                    a.behind = false;
                }
            }
            by(Duration::from_millis(50));
        }
        if std::mem::take(&mut s.keep) {
            unsaved.get_or_insert(now);
        }
        if let (Some(u), Some(f)) = (unsaved, &file) {
            if now - u >= Duration::from_secs(1) {
                unsaved = None;
                if let Err(e) = save(f, &s.kept.text()) {
                    eprintln!("phai-mixer: the volumes cannot be kept: {e}");
                }
            } else {
                by(Duration::from_secs(1));
            }
        }

        // what waits for each is given, and those who are done are let go
        programs.retain_mut(|(id, p)| {
            while !s.outbox(*id).is_empty() {
                match p.write(s.outbox(*id)) {
                    Ok(n) if n > 0 => s.sent(*id, n),
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    _ => {
                        s.left(*id);
                        return false;
                    }
                }
            }
            if let Some(why) = s.dead(*id) {
                // a program that does it over and over fills no log: ten a minute are told
                if now - telling.0 > Duration::from_secs(60) {
                    telling = (now, 0);
                }
                telling.1 += 1;
                if telling.1 <= 10 {
                    eprintln!("phai-mixer: a program is let go: {why}{}", if telling.1 == 10 { "; no more is said of it for a minute" } else { "" });
                }
                s.left(*id);
                return false;
            }
            true
        });
        askers.retain_mut(|a| a.say());

        // until something comes
        rests = rests.filter(|r| now - *r < Duration::from_secs(1));
        if rests.is_some() {
            by(Duration::from_secs(1));
        }
        fds.clear();
        let of = |fd: RawFd, read: bool, write: bool| c::PollFd { fd, events: if read { c::IN } else { 0 } | if write { c::OUT } else { 0 }, got: 0 };
        fds.extend(doors.iter().map(|d| of(d.as_raw_fd(), rests.is_none(), false)));
        fds.extend(programs.iter().map(|(id, p)| of(p.as_raw_fd(), s.hungry(*id), !s.outbox(*id).is_empty())));
        fds.extend(askers.iter().map(|a| of(a.s.as_raw_fd(), a.out.is_empty(), !a.out.is_empty())));
        // a signal just before the wait is seen within a minute even so
        let ms = sleep.map_or(60_000, |d| d.saturating_sub(now.elapsed()).as_micros().div_ceil(1000) as i32);
        (goes, busy) = (goes + 1, busy + now.elapsed());
        wait(&mut fds, ms);

        s.now = begun.elapsed().as_micros() as u64;
        let got: Vec<i16> = fds.iter().map(|f| f.got).collect();
        let n = programs.len();
        let mut i = 2;
        programs.retain_mut(|(id, p)| {
            let g = got[i];
            i += 1;
            if g & (c::IN | c::OVER) == 0 {
                return true;
            }
            if s.hungry(*id) {
                match p.read(&mut buf) {
                    Ok(n) if n > 0 => {
                        s.receive(*id, &buf[..n]);
                        return true;
                    }
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => return true,
                    _ => {}
                }
            } else if g & c::OVER == 0 {
                return true;
            }
            s.left(*id);
            false
        });
        let mut i = 2 + n;
        askers.retain_mut(|a| {
            let g = got[i];
            i += 1;
            g & (c::IN | c::OVER) == 0 || a.hear(&mut s)
        });

        // those who come
        for (d, door) in doors.iter().enumerate().filter(|d| got[d.0] != 0) {
            loop {
                let p = match door.accept() {
                    Ok((p, _)) => p,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::ConnectionAborted) => continue,
                    Err(e) => {
                        eprintln!("phai-mixer: nobody more can come now: {e}");
                        rests = Some(Instant::now());
                        break;
                    }
                };
                let Some((pid, uid)) = phai_sys::peer::who(&p) else { continue };
                if uid != me && uid != 0 || p.set_nonblocking(true).is_err() {
                    continue;
                }
                if d == 1 {
                    if askers.len() < CONTROLS {
                        cards(&mut s);
                        askers.push(Asker { s: p, root: uid == 0, watches: false, behind: false, line: vec![], out: vec![] });
                    }
                    continue;
                }
                cards(&mut s);
                let file = std::fs::read_link(format!("/proc/{pid}/exe")).map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(id) = s.connect(Peer { pid, file }) {
                    programs.push((id, p));
                }
            }
        }
    }
    if let (true, Some(f)) = (unsaved.is_some() || s.keep, &file) {
        let _ = save(f, &s.kept.text());
    }
    for o in &s.outputs {
        if let Way::Pipe { file, .. } = &o.way {
            Pipes(run.into()).remove_pipe(file);
        }
    }
    if s.say {
        eprintln!("phai-mixer: {goes} goes, {:.3} s at work of {:.1} s", busy.as_secs_f64(), begun.elapsed().as_secs_f64());
    }
    let _ = (std::fs::remove_file(native), std::fs::remove_file(steer));
    Ok(())
}
