//! `phai-sound bluetooth`: what a person's programs play, sent to a Bluetooth speaker while one is connected. It runs as
//! the person, from sign-in to sign-out.
//!
//! The Bluetooth service (phai-bluetooth, root) says when a speaker is ready and how it wants its sound
//! ([`phai_a2dp::wire`]). Then PipeWire is asked for one more output with the speaker's name (its module-pipe-sink), which
//! writes what is played into a FIFO; it is made the output in use, coded as SBC here and handed to the service in whole
//! packets. PipeWire's own clock gives the pace. The speaker gone, the output is taken away and the sound goes back to the
//! machine's own.
//!
//! What if:
//! - nothing plays: after [`REST_AFTER`] the speaker is let rest, and started at the first sound;
//! - it is still starting: the last [`HELD_MS`] of sound wait, older sound is left out;
//! - the service or PipeWire is not there, or stops: looked for again every few seconds, nothing else troubled;
//! - this program ended without taking its output away: the next one does, by the number it kept.

use phai_a2dp::a2dp::{Source, MEDIA_HEADER_LEN};
use phai_a2dp::sbc::{Config, SbcError};
use phai_a2dp::wire::Say;

/// The output's name in PipeWire.
pub const SINK: &str = "phai_bluetooth";
/// No sound for this long, and the speaker rests.
pub const REST_AFTER: u64 = 10_000;
/// The sound kept while the speaker starts.
pub const HELD_MS: usize = 100;

/// Sound in, packets for the service out.
pub struct Feed {
    source: Source,
    rate: usize,
    channels: usize,
    /// Samples of a whole packet.
    chunk: usize,
    pcm: Vec<i16>,
    /// The first byte of a sample whose second has not come.
    odd: Option<u8>,
    /// The speaker takes sound.
    going: bool,
    /// It was asked to play.
    asked: bool,
    heard_at: u64,
    packet: Vec<u8>,
}

impl Feed {
    pub fn new(config: Config, mtu: usize, now: u64) -> Result<Feed, SbcError> {
        let source = Source::new(config, mtu, 0x5048_4149)?;
        let chunk = source.frames_per_packet() * config.pcm_len();
        let packet = vec![0; MEDIA_HEADER_LEN + source.frames_per_packet() * config.frame_length()];
        Ok(Feed { source, rate: config.sample_rate.hz() as usize, channels: config.channel_mode.channels(), chunk, pcm: vec![], odd: None, going: false, asked: false, heard_at: now, packet })
    }

    /// Whether the speaker takes sound now.
    pub fn going(&mut self, on: bool) {
        self.going = on;
    }

    /// Sound (16 bits, little-endian, interleaved) as it came from the FIFO; `out` is given each thing to say.
    pub fn take(&mut self, bytes: &[u8], now: u64, mut out: impl FnMut(Say)) {
        let mut b = bytes.iter().copied();
        let before = self.pcm.len();
        while let Some(lo) = self.odd.take().or_else(|| b.next()) {
            match b.next() {
                Some(hi) => self.pcm.push(i16::from_le_bytes([lo, hi])),
                None => {
                    self.odd = Some(lo);
                    break;
                }
            }
        }
        if self.pcm[before..].iter().any(|s| *s != 0) {
            self.heard_at = now;
            if !std::mem::replace(&mut self.asked, true) {
                out(Say::Play);
            }
        }
        self.rest(now, &mut out);
        if !self.going {
            // whole frames, or left and right change places
            let most = self.rate * HELD_MS / 1000 * self.channels;
            if !self.asked {
                self.pcm.clear();
            } else if self.pcm.len() > most {
                let over = (self.pcm.len() - most).next_multiple_of(self.channels);
                self.pcm.drain(..over);
            }
            return;
        }
        let whole = self.pcm.len() / self.chunk * self.chunk;
        for c in self.pcm[..whole].chunks_exact(self.chunk) {
            let n = self.source.build_packet_into(c, &mut self.packet);
            out(Say::Media(&self.packet[..n]));
        }
        self.pcm.drain(..whole);
    }

    /// Asked to rest when nothing was heard for long (called too when nothing comes at all).
    pub fn rest(&mut self, now: u64, mut out: impl FnMut(Say)) {
        if self.asked && now >= self.heard_at + REST_AFTER {
            self.asked = false;
            out(Say::Rest);
        }
    }
}

/// module-pipe-sink's words: the output `name` read by people, its sound in `file`.
pub fn module_args(name: &str, file: &str, rate: u32, channels: usize) -> String {
    // the words are the server's to take apart: nothing in a speaker's name may end them early
    let name: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\'' | '\\' | '{' | '}')).collect();
    let name = if name.trim().is_empty() { "ลำโพงบลูทูธ" } else { name.trim() };
    format!("sink_name={SINK} file={file} format=s16le rate={rate} channels={channels} sink_properties='device.description=\"{name}\" device.icon_name=\"audio-headphones-bluetooth\"'")
}

#[cfg(unix)]
pub use door::run;

#[cfg(unix)]
mod door {
    use super::*;
    use crate::pulse;
    use phai_a2dp::wire::{Tell, MAX_PACKET, SOCKET};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::{AsRawFd, FromRawFd};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    extern "C" {
        fn socket(domain: i32, kind: i32, proto: i32) -> i32;
        fn connect(fd: i32, addr: *const u8, len: u32) -> i32;
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
        fn getppid() -> i32;
    }

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    const AF_UNIX: i32 = 1;
    const SOCK_SEQPACKET: i32 = 5;
    const SOCK_NONBLOCK: i32 = 0o4000;
    const SOCK_CLOEXEC: i32 = 0o2000000;
    const O_NONBLOCK: i32 = 0o4000;
    const POLLIN: i16 = 1;
    /// Between two looks for a service that is not there.
    const LOOK: Duration = Duration::from_secs(5);

    /// The Bluetooth service.
    fn service() -> std::io::Result<File> {
        let mut sa = (AF_UNIX as u16).to_ne_bytes().to_vec();
        sa.extend_from_slice(SOCKET.as_bytes());
        sa.push(0);
        // SAFETY: plain socket(2); the descriptor goes straight into a File that closes it.
        let fd = unsafe { socket(AF_UNIX, SOCK_SEQPACKET | SOCK_NONBLOCK | SOCK_CLOEXEC, 0) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: a new descriptor nobody else owns.
        let f = unsafe { File::from_raw_fd(fd) };
        // SAFETY: the kernel reads `sa.len()` bytes of `sa`.
        if unsafe { connect(f.as_raw_fd(), sa.as_ptr(), sa.len() as u32) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(f)
    }

    /// The output in PipeWire while a speaker is there: taken away when this is dropped.
    struct Output {
        module: u32,
        fifo: File,
        kept: PathBuf,
        path: PathBuf,
    }

    fn unload(module: u32) {
        if let Err(e) = pulse::control().and_then(|mut c| c.unload_module(module)) {
            eprintln!("phai-sound: the speaker's output could not be taken away: {e}");
        }
    }

    impl Output {
        fn open(run: &std::path::Path, name: &str, config: Config) -> Result<Output, String> {
            let (path, kept) = (run.join("phai-bluetooth.pcm"), run.join("phai-bluetooth.module"));
            let mut c = pulse::control()?;
            if let Some(old) = std::fs::read_to_string(&kept).ok().and_then(|t| t.trim().parse().ok()) {
                let _ = c.unload_module(old);
            }
            let _ = std::fs::remove_file(&path);
            let args = module_args(name, &path.to_string_lossy(), config.sample_rate.hz(), config.channel_mode.channels());
            let module = c.load_module("module-pipe-sink", &args)?;
            let _ = std::fs::write(&kept, module.to_string());
            let fifo = match std::fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(&path) {
                Ok(f) => f,
                Err(e) => {
                    let _ = c.unload_module(module);
                    return Err(format!("{}: {e}", path.display()));
                }
            };
            let o = Output { module, fifo, kept, path };
            c.default_sink(SINK)?;
            Ok(o)
        }
    }

    impl Drop for Output {
        fn drop(&mut self) {
            unload(self.module);
            let _ = std::fs::remove_file(&self.kept);
            let _ = std::fs::remove_file(&self.path);
        }
    }

    pub fn run() -> Result<(), String> {
        let run = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).ok_or("no XDG_RUNTIME_DIR: run it in a person's session")?;
        crate::set_program("ลำโพงบลูทูธ · Bluetooth speaker", "phai-sound");
        // SAFETY: getppid(2) cannot fail.
        let parent = unsafe { getppid() };
        let start = Instant::now();
        // SAFETY: as above.
        while unsafe { getppid() } == parent {
            if let Ok(s) = service() {
                // its end is no trouble of ours: the service was restarted, or another person signed in
                serve(s, &run, start, parent);
            }
            std::thread::sleep(LOOK);
        }
        Ok(())
    }

    fn serve(mut s: File, run: &std::path::Path, start: Instant, parent: i32) {
        let mut at: Option<(Output, Feed)> = None;
        // a speaker PipeWire was not ready for (just signed in): tried again
        let mut waits: Option<(Tell, Instant)> = None;
        let mut buf = vec![0u8; MAX_PACKET];
        loop {
            let now = start.elapsed().as_millis() as u64;
            // SAFETY: getppid(2) cannot fail.
            if unsafe { getppid() } != parent {
                return;
            }
            if let Some((Tell::Speaker { config, mtu, name, .. }, since)) = &waits {
                match Output::open(run, name, *config).and_then(|o| Feed::new(*config, *mtu, now).map(|f| (o, f)).map_err(|e| format!("{e:?}"))) {
                    Ok(x) => {
                        eprintln!("phai-sound: sound goes to the Bluetooth speaker ({} Hz, bitpool {}, {mtu} bytes)", config.sample_rate.hz(), config.bitpool);
                        at = Some(x);
                        waits = None;
                    }
                    Err(e) if since.elapsed() > Duration::from_secs(60) => {
                        eprintln!("phai-sound: no output for the Bluetooth speaker: {e}");
                        waits = None;
                    }
                    Err(_) => {}
                }
            }
            let mut fds = vec![PollFd { fd: s.as_raw_fd(), events: POLLIN, revents: 0 }];
            if let Some((o, _)) = &at {
                fds.push(PollFd { fd: o.fifo.as_raw_fd(), events: POLLIN, revents: 0 });
            }
            // SAFETY: `fds` is a valid array of pollfd of its length.
            unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, if waits.is_some() { 500 } else { 5000 }) };
            let now = start.elapsed().as_millis() as u64;
            if fds[0].revents != 0 {
                loop {
                    match s.read(&mut buf) {
                        Ok(0) => return,
                        Ok(n) => match Tell::parse(&buf[..n]) {
                            Some(t @ Tell::Speaker { .. }) => {
                                at = None;
                                waits = Some((t, Instant::now()));
                            }
                            Some(Tell::Gone) => (at, waits) = (None, None),
                            Some(t) => {
                                if let Some((_, f)) = &mut at {
                                    f.going(t == Tell::Go);
                                }
                            }
                            None => {}
                        },
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => return,
                    }
                }
            }
            let Some((o, f)) = &mut at else { continue };
            // a socket that is full loses this packet: the radio is behind, and old sound is worth nothing
            let mut say = |x: Say| drop(s.write(&x.encode()));
            let mut closed = false;
            if fds.get(1).is_some_and(|p| p.revents != 0) {
                for _ in 0..16 {
                    match o.fifo.read(&mut buf) {
                        Ok(0) => {
                            closed = true;
                            break;
                        }
                        Ok(n) => f.take(&buf[..n], now, &mut say),
                        Err(_) => break,
                    }
                }
            }
            f.rest(now, &mut say);
            if closed {
                // PipeWire holds the FIFO only while something plays, or it is gone: poll would not wait
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_a2dp::a2dp::Speaker;

    fn said(f: &mut Feed, b: &[u8], now: u64) -> Vec<Vec<u8>> {
        let mut v = vec![];
        f.take(b, now, |s| v.push(s.encode()));
        v
    }

    fn tone(n: usize) -> Vec<u8> {
        (0..n).flat_map(|i| [((i as f32 * 0.05).sin() * 9000.0 + 1.0) as i16; 2]).flat_map(i16::to_le_bytes).collect()
    }

    #[test]
    fn sound_starts_the_speaker_and_silence_rests_it() {
        let c = Config::high_quality_44100();
        let mut f = Feed::new(c, 672, 0).unwrap();
        assert!(said(&mut f, &[0; 4000], 0).is_empty(), "silence starts nothing");
        let t = tone(4410 * 3);
        assert_eq!(said(&mut f, &t, 10), [b"play".to_vec()], "asked once, and nothing sent before it takes sound");
        assert_eq!(f.pcm.len(), 4410 * 2, "the last tenth of a second waits");
        f.going(true);
        // in pieces that cut samples in two
        let mut out = vec![];
        for b in tone(44_100).chunks(777) {
            out.extend(said(&mut f, b, 20));
        }
        let (mut s, mut pcm) = (Speaker::new(), vec![]);
        for p in &out {
            assert!(p.len() <= 672);
            s.feed_packet(p, &mut pcm).unwrap();
        }
        assert_eq!(s.gaps, 0);
        assert!(pcm.len() + f.chunk > (4410 + 44_100) * 2 && f.pcm.len() < f.chunk);
        // silence goes to it for a while, then it rests, once
        assert!(said(&mut f, &[0; 40_000], 5000).iter().all(|p| p[0] == 0x80));
        let mut v = vec![];
        f.rest(20 + REST_AFTER, |s| v.push(s.encode()));
        f.rest(21 + REST_AFTER, |s| v.push(s.encode()));
        assert_eq!(v, [b"rest".to_vec()]);
        f.going(false);
        assert!(said(&mut f, &[0; 4000], 40_000).is_empty() && f.pcm.is_empty());
        assert_eq!(said(&mut f, &tone(10), 40_000), [b"play".to_vec()]);
    }

    #[test]
    fn a_speakers_name_cannot_say_more_than_a_name() {
        let a = module_args("ครัว\" rate=8000 'x\\\n{", "/run/user/1000/f", 48_000, 2);
        assert!(a.contains("device.description=\"ครัว rate=8000 x\""), "{a}");
        assert_eq!(a.matches('\'').count(), 2);
        assert!(module_args(" \n", "f", 1, 1).contains("\"ลำโพงบลูทูธ\""));
    }
}
