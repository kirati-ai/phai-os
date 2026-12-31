//! phai-sound: where Phai's programs' sound goes (เพลงไผ่ and วิดีโอไผ่ share it; lifted from
//! phai-music's `output` and `mix` on 2026-12-12, unchanged).
//!
//! Where the sound goes. Phai Desktop runs PipeWire (desktop/iso: pipewire, wireplumber,
//! pipewire-pulse), which holds the sound card and mixes every program's sound; programs reach it
//! through its PulseAudio door, the socket `$XDG_RUNTIME_DIR/pulse/native` (the way Firefox and
//! mpv play on Phai Desktop today). So เพลงไผ่ speaks that protocol itself ([`pulse`]): its sound
//! is mixed with the others, the menu bar's volume and mute (wpctl) work on it, and the card is
//! never taken from anyone. Where no sound server runs (Phai Server, a rescue boot), it plays on
//! the sound card itself through the kernel's ALSA PCM interface ([`alsa`], ioctls of
//! include/uapi/sound/asound.h), and says so when the card is busy or there is none.
//!
//! Every sink takes stereo floats; a sink that cannot play the song's rate says the rate it
//! plays at, and the player changes the rate (mix::Rate).

// the parts each way needs are used where it runs (ALSA on Linux, the socket on Unix); elsewhere
// only their tests use them
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod alsa;
#[cfg_attr(not(unix), allow(dead_code))]
pub mod pulse;

pub mod mix;

/// The PulseAudio protocol's values and packets, for its two sides: [`pulse`] asks, phai-mixer answers.
pub mod tags;

/// Sound to a Bluetooth speaker, from the person's PipeWire to the Bluetooth service.
pub mod speaker;

/// The card's own mixer, for a sound before anybody signs in.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]

/// เสียงของระบบ: Phai OS's own sounds (signing in, locking, notices), made, written and played.
pub mod chime;

/// Where the sound goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Out {
    /// PipeWire when it runs, else the sound card itself.
    #[default]
    Auto,
    /// PipeWire (through its PulseAudio door), shared with every program.
    Server,
    /// The sound card itself (ALSA), for a machine with no sound server.
    Card,
}

/// A place the sound is played: written to from the player's sound thread only.
pub trait Sink: Send {
    /// The rate it plays at (frames a second).
    fn rate(&self) -> u32;
    /// Stereo frames, interleaved, -1 to 1: waits until the device has taken them.
    /// Never while held: a held device takes nothing, and the thread that waits here is the one
    /// that would let it go on.
    fn write(&mut self, frames: &[f32]) -> Result<(), String>;
    /// Held (paused) or going on.
    fn pause(&mut self, held: bool);
    /// What it holds not yet heard thrown away (a jump to another time, another song).
    fn flush(&mut self);
    /// How many seconds of what was written are not yet heard.
    fn delay(&self) -> f64;
    /// Waits until all that was written is heard, `at_most` that long: only then may the program end, for its stream ends
    /// with it. A device that cannot say when is waited for by its [`Sink::delay`].
    fn finish(&mut self, at_most: std::time::Duration) {
        let left = std::time::Duration::from_secs_f64(self.delay().clamp(0.0, 2.0) + 0.05);
        std::thread::sleep(left.min(at_most));
    }
    /// Its name, for people: "PipeWire", "การ์ดเสียง HDA Intel PCH".
    fn name(&self) -> String;
}

/// Opens where the sound goes at `rate`, as the settings say; why not, in Thai, when it cannot.
static PROGRAM: std::sync::OnceLock<(&'static str, &'static str)> = std::sync::OnceLock::new();

/// Whose sound it is, as the sound server shows it (`wpctl status`, the volume mixer): the name
/// people read (Thai first: "วิดีโอไผ่ · Phai Video") and the program's id ("phai-player").
/// Said once, before the first [`open`]; a program that says nothing is named by its own binary.
pub fn set_program(name: &'static str, id: &'static str) {
    let _ = PROGRAM.set((name, id));
}

/// The name and id [`set_program`] gave, else the binary's name for both.
pub fn program() -> (&'static str, &'static str) {
    *PROGRAM.get_or_init(|| {
        let bin = std::env::args().next().and_then(|a| std::path::Path::new(&a).file_stem().map(|s| s.to_string_lossy().into_owned())).unwrap_or_else(|| "phai".into());
        let bin: &'static str = Box::leak(bin.into_boxed_str());
        (bin, bin)
    })
}

/// Whether this machine has a sound server for its people, running yet or not.
pub fn server_installed() -> bool {
    cfg!(unix) && ["/usr/local/bin/phai-mixer", "/usr/bin/pipewire-pulse"].iter().any(|p| std::path::Path::new(p).exists())
}

pub fn open(out: Out, rate: u32, song: &str) -> Result<Box<dyn Sink>, String> {
    let server = || pulse::Pulse::open(rate, song).map(|p| Box::new(p) as Box<dyn Sink>);
    let card = || alsa::Card::open(rate).map(|c| Box::new(c) as Box<dyn Sink>);
    match out {
        Out::Server => server(),
        Out::Card => card(),
        Out::Auto => match server() {
            Ok(s) => Ok(s),
            // no sound server: the card itself (on Phai Desktop the server holds it, so this is only
            // for machines without one)
            Err(why) => card().or_else(|c| {
                // the session's sound server not come yet (it waits for the sign-in sound to end): waited for, 5 s at most
                let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while server_installed() && std::time::Instant::now() < until {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    if let Ok(s) = server() {
                        return Ok(s);
                    }
                }
                Err(if pulse::socket().is_some() { why } else { c })
            }),
        },
    }
}
