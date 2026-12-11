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

use crate::settings::Out;

/// A place the sound is played: written to from the player's sound thread only.
pub trait Sink: Send {
    /// The rate it plays at (frames a second).
    fn rate(&self) -> u32;
    /// Stereo frames, interleaved, -1 to 1: waits until the device has taken them.
    fn write(&mut self, frames: &[f32]) -> Result<(), String>;
    /// Held (paused) or going on.
    fn pause(&mut self, held: bool);
    /// What it holds not yet heard thrown away (a jump to another time, another song).
    fn flush(&mut self);
    /// How many seconds of what was written are not yet heard.
    fn delay(&self) -> f64;
    /// Its name, for people: "PipeWire", "การ์ดเสียง HDA Intel PCH".
    fn name(&self) -> String;
}

/// Opens where the sound goes at `rate`, as the settings say; why not, in Thai, when it cannot.
pub fn open(out: Out, rate: u32, song: &str) -> Result<Box<dyn Sink>, String> {
    let server = || pulse::Pulse::open(rate, song).map(|p| Box::new(p) as Box<dyn Sink>);
    let card = || alsa::Card::open(rate).map(|c| Box::new(c) as Box<dyn Sink>);
    match out {
        Out::Server => server(),
        Out::Card => card(),
        Out::Auto => match server() {
            Ok(s) => Ok(s),
            // no PipeWire: the card itself (on Phai Desktop PipeWire holds it, so this is only
            // for machines without a sound server)
            Err(why) => card().map_err(|c| if pulse::socket().is_some() { why } else { c }),
        },
    }
}
