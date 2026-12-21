//! `phai-sound`: Phai OS's system sounds (chime.rs).
//!
//!   phai-sound make DIR     write every sound as DIR/ID.wav (the CD's build, on the build computer)
//!   phai-sound drafts DIR   the shutdown sound's drafts (chime::SHUTDOWN_DRAFTS) as DIR/ก.wav..., and the sign-in
//!                           sound as DIR/startup.wav, at 44.1 kHz, for the owner to choose by ear
//!   phai-sound play ID      play one, as the person whose session it is (phai-display runs it)
//!   phai-sound off | on     the person's own switch (ตั้งค่า > เสียง > เสียงของระบบ)
//!   phai-sound state        "on" or "off"
//!   phai-sound shutdown off | on | state   the shutdown sound's own switch (on unless turned off)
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
        Some("drafts") => match arg(1) {
            Some(dir) => drafts(Path::new(dir)),
            None => Err("usage: phai-sound drafts DIR".into()),
        },
        Some("play") => match arg(1).and_then(chime::event) {
            Some(e) => play(e),
            None => Err(format!("no such sound: {} (phai-sound list)", arg(1).unwrap_or(""))),
        },
        Some("off") => set(false),
        Some("on") => set(true),
        Some("shutdown") => match arg(1) {
            Some("off") => set_in(shutdown_file(), false),
            Some("on") => set_in(shutdown_file(), true),
            Some("state") => {
                println!("{}", if shutdown_on() { "on" } else { "off" });
                Ok(())
            }
            _ => Err("usage: phai-sound shutdown on | off | state".into()),
        },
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
        _ => Err("usage: phai-sound make DIR | play ID | on | off | state | list".into()),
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

fn drafts(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let list = chime::SHUTDOWN_DRAFTS.iter().map(|(id, letter, _)| (*id, letter.to_string())).chain([("login", "startup".to_string())]);
    for (id, name) in list {
        let x = chime::render(id).ok_or("no recipe")?;
        let y = phai_sound::mix::Rate::new(chime::RATE, 44100).run(&x);
        let p = dir.join(format!("{name}.wav"));
        std::fs::write(&p, chime::wav_at(&y, 44100)).map_err(|err| format!("{}: {err}", p.display()))?;
        println!("{} {:.2} s ({id})", p.display(), y.len() as f64 / 2.0 / 44100.0);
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

/// The shutdown sound's own switch (เสียงตอนปิดเครื่อง): `~/.config/phai/sounds-shutdown` holds "off" while it is
/// off; on by default. System sounds off silence it too.
fn shutdown_file() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| Path::new(&h).join(".config/phai/sounds-shutdown"))
}

fn shutdown_on() -> bool {
    shutdown_file().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.trim() != "off").unwrap_or(true)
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
fn play(_: chime::Event) -> Result<(), String> {
    Err("plays on Phai OS only".into())
}

#[cfg(unix)]
fn play(e: chime::Event) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
    // a watchdog: whatever happens, the program ends 10 s after it started
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(10));
        std::process::exit(0);
    });
    if !on() || (e.id == "shutdown" && !shutdown_on()) {
        return Ok(());
    }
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
    let has_server = Path::new("/usr/bin/pipewire-pulse").exists() || phai_sound::pulse::socket().is_some();
    let mut sink = if has_server {
        loop {
            match phai_sound::open(phai_sound::Out::Server, chime::RATE, e.thai) {
                Ok(s) => break s,
                Err(why) if t0.elapsed() > Duration::from_secs(6) => return Err(format!("PipeWire did not come: {why}")),
                Err(_) => std::thread::sleep(Duration::from_millis(150)),
            }
        }
    } else {
        phai_sound::open(phai_sound::Out::Card, chime::RATE, e.thai)?
    };
    let mut rate = phai_sound::mix::Rate::new(chime::RATE, sink.rate());
    for block in frames.chunks(2 * 2400) {
        sink.write(&rate.run(block))?;
    }
    // what was written is heard before the program (and its stream) ends
    std::thread::sleep(Duration::from_secs_f64(sink.delay().clamp(0.0, 2.0) + 0.05));
    Ok(())
}
