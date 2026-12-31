//! `phai-player [FILM]`, วิดีโอไผ่ · Phai Video: Phai Desktop's video player (phai-video ภ2). Its
//! window is a Phai Studio form (player.phf) run by phai-app; films are read (MKV, WebM, MP4, IVF),
//! decoded (VP9; Opus, AAC, Vorbis, MP3, FLAC) and shown by Phai's own Rust (phai-video,
//! phai-audio), the sound played through PipeWire or the card (phai-sound). Given a file, it plays it; with `--full`, in full screen.
//!
//! `phai-player --picture OUT.png [FILM] [--at SECONDS] [--scale S] [--subs FILE] [--full]`
//! draws the window to a PNG (on Windows too): the film's frame at that time, no sound.

mod engine;
mod player;
mod player_ui;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"))
}

/// The value after `flag`.
fn at<'a>(args: &'a [String], flag: &str) -> Option<&'a String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1))
}

fn main() {
    phai_sound::set_program("วิดีโอไผ่ · Phai Video", "phai-player");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let with_value = ["--picture", "--scale", "--at", "--subs", "--bench"];
    let mut files = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if with_value.contains(&args[i].as_str()) {
            i += 2;
            continue;
        }
        if !args[i].starts_with("--") {
            files.push(PathBuf::from(&args[i]));
        }
        i += 1;
    }
    if let Some(i) = args.iter().position(|a| a == "--bench") {
        let film = args.get(i + 1).map(PathBuf::from).unwrap_or_default();
        let (w, h) = args.get(i + 2).and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((1920, 1080));
        match engine::bench(&film, w, h, args.get(i + 3).and_then(|s| s.parse().ok()).unwrap_or(0)) {
            Ok(words) => println!("{words}"),
            Err(e) => {
                eprintln!("phai-player: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(out) = at(&args, "--picture") {
        if let Some(s) = at(&args, "--scale").and_then(|s| s.parse::<f32>().ok()) {
            phai_ui::drawn::set_scale(s);
        }
        // a home of its own: the picture shows no film's remembered place
        let mut p = player::Player::open(std::env::temp_dir().join("phai-player-picture"));
        phai_ui::drawn::Program::full_screen(&mut p, args.iter().any(|a| a == "--full"));
        p.still = true;
        if let Some(f) = files.first() {
            p.play_file(f);
            if let Some(e) = &mut p.engine {
                e.set_paused(true);
                if let Some(s) = at(&args, "--at").and_then(|s| s.parse::<f64>().ok()) {
                    e.seek((s * 1e9) as u64);
                }
            }
            if let Some(s) = at(&args, "--subs") {
                phai_ui::drawn::Program::files_dropped(&mut p, 0, 0, vec![PathBuf::from(s)]);
            }
            // drawn once so the engine knows the picture's size, then the frame waited for
            let _ = phai_ui::drawn::picture_scaled(&mut p, None);
            let until = Instant::now() + Duration::from_secs(20);
            while Instant::now() < until {
                if phai_ui::drawn::Program::tick(&mut p) && p.engine.as_ref().is_some_and(|e| e.shown.is_some()) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            p.show();
        }
        let c = phai_ui::drawn::picture_scaled(&mut p, None);
        if let Err(e) = phai_ui::drawn::save_png(&c, Path::new(out)) {
            eprintln!("phai-player: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    let mut p = player::Player::open(home());
    if let Some(f) = files.first() {
        p.play_file(f);
    }
    if args.iter().any(|a| a == "--full") {
        p.toggle_full();
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_ui::drawn::run("วิดีโอไผ่ · Phai Video", "phai-player", &mut p) {
        eprintln!("phai-player: {e}");
        std::process::exit(1);
    }
    #[cfg(not(any(unix, windows)))]
    eprintln!("phai-player runs on Phai Desktop; here: phai-player --picture OUT.png FILM");
}
