//! `phai-sound`: Phai OS's system sounds (chime.rs).
//!
//!   phai-sound make DIR     write every sound as DIR/ID.wav (the CD's build, on the build computer)
//!   phai-sound play ID      play one, as the person whose session it is (phai-display runs it)
//!   phai-sound off | on     the person's own switch (ตั้งค่า > เสียง > เสียงของระบบ)
//!   phai-sound state        "on" or "off"
//!   phai-sound startup off | on | state    เสียงตอนเปิดเครื่อง: the sign-in sound's own switch (on unless turned off)
//!   phai-sound shutdown off | on | state   เสียงตอนปิดเครื่อง: the shutdown sound's own switch (on unless turned off)
//!   phai-sound bluetooth    what the person's programs play, sent to a Bluetooth speaker while one is connected (speaker.rs);
//!                           started with the session, runs until it ends
//!   phai-sound list         the sounds' ids and Thai names
//!
//! What if, for `play`:
//! - the person turned system sounds off: nothing plays;
//! - it is the moment of signing in and PipeWire is still starting: it waits for PipeWire's socket
//!   (up to 6 s) and plays then; PipeWire never comes: it ends quietly, never taking the sound card
//!   from the PipeWire that may still come (the screen never waits on it: it is a program of its own);
//! - no sound server on the machine (Phai Server, a rescue boot): the sound card itself, and nothing
//!   when there is none or it is busy;
//! - many notices at once: a notice within 1 s of the last sound is skipped (sign-in, lock and unlock
//!   never are), so a burst is one sound, not a rattle;
//! - the file is missing or damaged: the sound is made again here (about 0.1 s);
//! - the card plays at another rate: changed to it (mix::Rate);
//! - it hangs: it ends by itself 10 s after it started.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phai_sound::chime;

/// Where the CD keeps the sounds.
#[cfg(unix)]
const DIR: &str = "/usr/share/sounds/phai";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    let r = match arg(0) {
        Some("make") => match arg(1) {
            Some(dir) => make(Path::new(dir)),
            None => Err("usage: phai-sound make DIR".into()),
        },
        Some("play") => match arg(1).and_then(chime::event) {
            Some(e) => play(e, arg(2) == Some("--card")),
            None => Err(format!("no such sound: {} (phai-sound list)", arg(1).unwrap_or(""))),
        },
        Some("off") => set(false),
        Some("on") => set(true),
        Some(which @ ("startup" | "shutdown")) => {
            let file = own_file(which);
            match arg(1) {
                Some("off") => set_in(file, false),
                Some("on") => set_in(file, true),
                Some("state") => {
                    println!("{}", if switched_on(file) { "on" } else { "off" });
                    Ok(())
                }
                _ => Err(format!("usage: phai-sound {which} on | off | state")),
            }
        }
        Some("state") => {
            println!("{}", if on() { "on" } else { "off" });
            Ok(())
        }
        Some("list") => {
            for e in chime::EVENTS {
                println!("{:12} {}", e.id, e.thai);
            }
            Ok(())
        }
        #[cfg(unix)]
        Some("bluetooth") => phai_sound::speaker::run(),
        _ => Err("usage: phai-sound make DIR | play ID | bluetooth | on | off | state | list".into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-sound: {e}");
            ExitCode::FAILURE
        }
    }
}

fn make(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in chime::EVENTS {
        let x = chime::render(e.id).ok_or("no recipe")?;
        let p = dir.join(format!("{}.wav", e.id));
        std::fs::write(&p, chime::wav(&x)).map_err(|err| format!("{}: {err}", p.display()))?;
        println!("{} {:.2} s ({})", p.display(), x.len() as f64 / 2.0 / chime::RATE as f64, e.id);
    }
    Ok(())
}

/// The person's switch: `~/.config/phai/sounds` holds "off" while their system sounds are off.
fn switch_file() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| Path::new(&h).join(".config/phai/sounds"))
}

/// Whether the person's system sounds are on (they are unless the switch says "off").
fn on() -> bool {
    switch_file().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.trim() != "off").unwrap_or(true)
}

/// The startup and shutdown sounds' own switches (แผงควบคุม › เสียง: เสียงตอนเปิดเครื่อง, เสียงตอนปิดเครื่อง):
/// `~/.config/phai/sounds-startup` and `sounds-shutdown` hold "off" while one is off; on by default.
fn own_file(which: &str) -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| Path::new(&h).join(format!(".config/phai/sounds-{which}")))
}

fn switched_on(file: Option<PathBuf>) -> bool {
    file.and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.trim() != "off").unwrap_or(true)
}

#[cfg_attr(not(unix), allow(dead_code))]
/// Whether the sound `id` plays: system sounds on, and for the sign-in (เสียงตอนเปิดเครื่อง) and the shutdown
/// (เสียงตอนปิดเครื่อง) their own switch on too; system sounds off silence both.
fn allowed(id: &str, sounds: bool, startup: bool, shutdown: bool) -> bool {
    sounds && match id {
        "login" => startup,
        "shutdown" => shutdown,
        _ => true,
    }
}

fn set(on: bool) -> Result<(), String> {
    set_in(switch_file(), on)
}

fn set_in(file: Option<PathBuf>, on: bool) -> Result<(), String> {
    let p = file.ok_or("no HOME")?;
    if on {
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", p.display())),
            _ => Ok(()),
        }
    } else {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&p, "off\n").map_err(|e| format!("{}: {e}", p.display()))
    }
}

#[cfg(not(unix))]
fn play(_: chime::Event, _: bool) -> Result<(), String> {
    Err("plays on Phai OS only".into())
}

#[cfg(unix)]
/// `card`: to the sound card itself, whose PipeWire is not started yet (the sign-in sound, begun with the press), at the volume the
/// person left there; a card that cannot be had is no matter: PipeWire is waited for as always.
fn play(e: chime::Event, card: bool) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
    // a watchdog: whatever happens, the program ends 15 s after it started (6 for PipeWire, 6 for the card, the sound)
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(15));
        std::process::exit(0);
    });
    if !allowed(e.id, on(), switched_on(own_file("startup")), switched_on(own_file("shutdown"))) {
        return Ok(());
    }
    // at power off the machine waits at most 4.5 s (phai-display): PipeWire is waited for 1 s, not 6
    let wait_server = Duration::from_secs(if e.id == "shutdown" { 1 } else { 6 });
    // a notice right after another sound is skipped: a burst is one sound
    let last = std::env::var_os("XDG_RUNTIME_DIR").map(|d| Path::new(&d).join("phai-sound.last"));
    if let Some(p) = &last {
        let recent = std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|d| d < Duration::from_secs(1));
        if e.skippable && recent {
            return Ok(());
        }
        let _ = std::fs::write(p, e.id);
    }
    let frames = std::fs::read(Path::new(DIR).join(format!("{}.wav", e.id)))
        .map_err(|x| x.to_string())
        .and_then(|b| chime::read_wav(&b))
        .or_else(|why| {
            eprintln!("phai-sound: {}.wav: {why}; making it again", e.id);
            chime::render(e.id).ok_or_else(|| "no recipe".to_string())
        })?;
    phai_sound::set_program("เสียงของระบบ · Phai sounds", "phai-sound");
    // PipeWire where the machine has it (waited for while the session starts), else the card
    // (shutting down from the login page there is no session, so no PipeWire to wait for: the card)
    let running = phai_sound::pulse::socket().is_some();
    let has_server = running || (e.id != "shutdown" && phai_sound::server_installed());
    let direct = if card { phai_sound::open(phai_sound::Out::Card, chime::RATE, e.thai).map_err(|why| eprintln!("phai-sound: {why}")).ok() } else { None };
    if card && direct.is_none() {
        // whoever starts PipeWire waits for this program: another waits for PipeWire
        let me = std::env::current_exe().map_err(|x| x.to_string())?;
        return std::process::Command::new(me).args(["play", e.id]).spawn().map(drop).map_err(|x| x.to_string());
    }
    let (played_direct, gain) = (direct.is_some(), if direct.is_some() { phai_sound::mix::left_at(&left_volumes(), &first_output()) } else { 1.0 });
    let mut sink = if let Some(s) = direct {
        s
    } else if has_server {
        loop {
            match phai_sound::open(phai_sound::Out::Server, chime::RATE, e.thai) {
                Ok(s) => break s,
                Err(why) if t0.elapsed() > wait_server => return Err(format!("the sound server did not come: {why}")),
                Err(_) => std::thread::sleep(Duration::from_millis(150)),
            }
        }
    } else {
        phai_sound::open(phai_sound::Out::Card, chime::RATE, e.thai)?
    };
    let mut rate = phai_sound::mix::Rate::new(chime::RATE, sink.rate());
    // the first sound of a session wakes the card and its amplifier: a moment of silence first, so no note is lost to it
    if e.id == "login" {
        let part = if played_direct { 20 } else { 5 };
        sink.write(&vec![0.0; sink.rate() as usize / part * 2])?;
    }
    for block in frames.chunks(2 * 2400) {
        let block: Vec<f32> = block.iter().map(|x| x * gain).collect();
        sink.write(&rate.run(&block))?;
    }
    // what was written is heard before the program (and its stream) ends
    sink.finish(Duration::from_secs(if e.id == "shutdown" { 2 } else { 8 }));
    Ok(())
}

/// The output [`phai_sound::Out::Card`] plays to, by its name in the session's PipeWire (phai-display's sound.rs).
#[cfg(unix)]
fn first_output() -> String {
    let outs = phai_sound::alsa::abi::outputs(&std::fs::read_to_string("/proc/asound/pcm").unwrap_or_default());
    outs.first().map(|(c, d, _)| format!("phai.card{c}.dev{d}")).unwrap_or_default()
}

/// phai-mixer's record of each output's volume as the person left it, else WirePlumber's (empty when there is none yet).
#[cfg(unix)]
fn left_volumes() -> String {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/state")));
    state.and_then(|d| std::fs::read(d.join("phai-mixer/kept")).or_else(|_| std::fs::read(d.join("wireplumber/stream-properties"))).ok()).filter(|b| b.len() < 1 << 20).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// เสียงตอนเปิดเครื่อง and เสียงตอนปิดเครื่อง: each its own switch; system sounds off silence both;
    /// the other sounds follow system sounds alone.
    #[test]
    fn the_switches() {
        assert!(allowed("login", true, true, true) && allowed("shutdown", true, true, true));
        assert!(!allowed("login", true, false, true) && allowed("shutdown", true, false, true));
        assert!(allowed("login", true, true, false) && !allowed("shutdown", true, true, false));
        assert!(!allowed("login", false, true, true) && !allowed("shutdown", false, true, true) && !allowed("lock", false, true, true));
        assert!(allowed("lock", true, false, false));
        // a switch file: "off" is off, anything else or none is on
        let dir = std::env::temp_dir().join(format!("phai-sound-switch-{}", std::process::id()));
        let f = dir.join("sounds-startup");
        assert!(switched_on(Some(f.clone())) && switched_on(None));
        set_in(Some(f.clone()), false).unwrap();
        assert!(!switched_on(Some(f.clone())));
        set_in(Some(f.clone()), true).unwrap();
        assert!(switched_on(Some(f.clone())));
        set_in(Some(f.clone()), true).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
