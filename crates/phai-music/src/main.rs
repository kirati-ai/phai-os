//! `phai-music [FILE|FOLDER|PLAYLIST...]`, เพลงไผ่ · Phai Music: Phai Desktop's music player
//! (milestone ด8). Its window is a Phai Studio form (music.phf) run by phai-app; the library is the
//! person's เพลง and Music folders and those added in its settings (~/.config/phai/music.conf),
//! read by a thread and kept in ~/.cache/phai/music-library.tsv; playlists are M3U8 files in
//! ~/.config/phai/music-playlists. Songs are decoded by phai-audio (FLAC, Ogg Vorbis, WAV) and
//! played through PipeWire's PulseAudio door, or the sound card itself where no sound server runs
//! (output.rs says why). Given files, it plays them.
//!
//! `phai-music --picture OUT.png [--scale S] [--demo DIR] [--page NAME] [--open-first]
//! [--playing N] [--find WORDS] [--en]` draws the window to a PNG (on Windows too): with `--demo`,
//! a made-up library of songs written into DIR (FLAC with covers, a WAV, a damaged file, an MP3)
//! stands for the person's.

mod demo;
mod library;
mod music;
mod music_ui;
mod player;
mod playlist;
mod queue;
mod settings;
mod tags;

// the sound output and mixing, shared with วิดีโอไผ่
use phai_sound as output;
use phai_sound::mix;

use std::path::{Path, PathBuf};

fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"))
}

/// The value after `flag`.
fn at<'a>(args: &'a [String], flag: &str) -> Option<&'a String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1))
}

/// A made-up home for pictures: DIR/home with its เพลง holding the demo's songs (written once).
fn demo_home(dir: &Path) -> std::io::Result<PathBuf> {
    let home = dir.join("home");
    let music = home.join("เพลง");
    if !music.is_dir() {
        std::fs::create_dir_all(&music)?;
        demo::write(&music)?;
    }
    Ok(home)
}

fn main() {
    phai_sound::set_program("เพลงไผ่ · Phai Music", "phai-music");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = at(&args, "--picture").cloned();
    let with_value = ["--picture", "--scale", "--demo", "--page", "--playing", "--find"];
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
    let home = match at(&args, "--demo") {
        Some(d) => match demo_home(Path::new(d)) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("phai-music: {d}: {e}");
                std::process::exit(1);
            }
        },
        None => home(),
    };
    let mut m = music::Music::open(home);
    if args.iter().any(|a| a == "--en") {
        music_ui::set_language(phai_ui::drawn::Program::live_mut(&mut m), "en");
        m.show();
    }
    if let Some(out) = out {
        if let Some(s) = at(&args, "--scale").and_then(|s| s.parse::<f32>().ok()) {
            phai_ui::drawn::set_scale(s);
        }
        m.still = true;
        m.rescan();
        if let Some(n) = at(&args, "--playing").and_then(|s| s.parse::<usize>().ok()) {
            m.show_playing(n, 61.0);
        }
        if let Some(p) = at(&args, "--page") {
            m.set_page(p);
        }
        if args.iter().any(|a| a == "--open-first") {
            m.open_first();
            m.choose_row(1);
        }
        if let Some(w) = at(&args, "--find") {
            m.find(w);
        }
        m.set_page_covers();
        let c = phai_ui::drawn::picture_scaled(&mut m, None);
        if let Err(e) = phai_ui::drawn::save_png(&c, Path::new(&out)) {
            eprintln!("phai-music: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    m.rescan();
    if !files.is_empty() {
        m.play_files(&files);
    }
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_ui::drawn::run("เพลงไผ่ · Phai Music", "phai-music", &mut m) {
        eprintln!("phai-music: {e}");
        std::process::exit(1);
    }
    #[cfg(not(any(unix, windows)))]
    eprintln!("phai-music runs on Phai Desktop; here: phai-music --picture OUT.png --demo DIR");
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_ui::drawn::Program;

    /// Phai Music's icons (for phai-display's set, assets/icons): each read by phai-icon's checker
    /// of Phai's SVG subset (docs/icons.md), the 24-unit and the 16-unit file alike, and drawn.
    #[test]
    fn the_icons_are_phai_icons() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("icons");
        let names = ["play", "pause", "prev", "next", "shuffle", "repeat", "repeat-one", "music", "album", "playlist"];
        for n in names {
            for (file, px) in [(dir.join(format!("{n}.svg")), 24), (dir.join("16").join(format!("{n}.svg")), 16)] {
                let text = std::fs::read_to_string(&file).unwrap();
                let icon = phai_icon::read(&text, phai_icon::Kind::Icon).unwrap_or_else(|e| panic!("{}: {e:?}", file.display()));
                let img = phai_icon::draw::draw(&icon, px, px, (255, 255, 255));
                let inked = img.rgba.chunks(4).filter(|p| p[3] > 128).count();
                assert!(inked > px * 2, "{n} at {px}: drawn ({inked} pixels)");
            }
        }
    }

    fn demo_music(tag: &str) -> (PathBuf, music::Music) {
        let dir = std::env::temp_dir().join(format!("phai-music-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = demo_home(&dir).unwrap();
        let mut m = music::Music::open(home);
        m.still = true;
        m.rescan();
        (dir, m)
    }

    /// The library shown on every page: the songs with their columns, the albums with covers, the
    /// artists, the folders; a search narrows the page; the first run shows its card.
    #[test]
    fn every_page_shows_the_library() {
        let (dir, mut m) = demo_music("pages");
        let n = m.lib.len();
        assert_eq!(n, 15, "12 songs, a WAV, a damaged file, an MP3");
        assert_eq!(m.live().lists["list"].rows.len(), n);
        assert!(m.live().text["count"].starts_with("15 เพลง"), "{}", m.live().text["count"]);
        assert!(m.live().hidden.contains("welcome"));
        m.set_page("albums");
        let albums = &m.live().lists["list"];
        assert!(albums.rows.iter().any(|r| r.words == "ฤดูหนาว" && r.picture.is_some()), "a cover on ฤดูหนาว");
        m.set_page("artists");
        assert!(m.live().lists["list"].rows.iter().any(|r| r.words == "วงใบไผ่" && r.more.contains("1 อัลบั้ม")));
        m.set_page("albums");
        let k = m.live().lists["list"].rows.iter().position(|r| r.words == "ฤดูหนาว").unwrap();
        m.choose_row(k);
        Program::open_row(&mut m, "list", k);
        assert_eq!(m.live().text["heading"], "ฤดูหนาว");
        assert_eq!(m.live().lists["list"].rows[0].words, "ลมหนาวที่ดอยสูง", "album order");
        assert!(!m.live().off.contains("back"));
        Program::key(&mut m, phai_ui::drawn::Key::Escape);
        assert_eq!(m.page, music::Page::Albums);
        m.set_page("songs");
        m.find("ชายหาด");
        let rows = &m.live().lists["list"].rows;
        assert!(!rows.is_empty() && rows.iter().all(|r| r.cells[1] == "ชายหาด"), "{:?}", rows.iter().map(|r| &r.words).collect::<Vec<_>>());
        // the settings page: its folder and how many songs
        m.find("");
        m.set_page("settings");
        assert!(m.live().text["scan_note"].contains("15 เพลง"), "{}", m.live().text["scan_note"]);
        assert!(m.live().hidden.contains("list") && !m.live().hidden.contains("folders"));
        // a person with no music: the first-run card
        let empty = dir.join("empty-home");
        std::fs::create_dir_all(&empty).unwrap();
        let mut e = music::Music::open(empty);
        e.still = true;
        e.rescan();
        assert!(!e.live().hidden.contains("welcome") && e.live().hidden.contains("list"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Playing as a person plays (no sound here: `still`): a song opened plays the page's songs
    /// after it; next, previous, shuffle, repeat and the queue's menu; kept for next time.
    #[test]
    fn playing_and_the_queue() {
        let (dir, mut m) = demo_music("play");
        m.set_page("songs");
        Program::open_row(&mut m, "list", 2);
        let first = m.queue.current_path().cloned().unwrap();
        assert_eq!(m.queue.len(), 15);
        assert!(m.live().lists["list"].rows[2].strong, "the one playing is marked");
        assert!(m.live().hidden.contains("play") && !m.live().hidden.contains("pause"));
        assert!(Program::title(&m).unwrap().ends_with(" - เพลงไผ่ · Phai Music"));
        Program::menu(&mut m, "next_menu");
        assert_ne!(m.queue.current_path(), Some(&first));
        Program::menu(&mut m, "prev_menu");
        assert_eq!(m.queue.current_path(), Some(&first));
        Program::menu(&mut m, "repeat_one");
        assert!(m.live().hidden.contains("repeat") && !m.live().hidden.contains("repeat1"));
        Program::menu(&mut m, "shuffle_menu");
        assert!(m.queue.shuffle && m.live().checked.contains("shuffle"));
        assert_eq!(m.queue.current_path(), Some(&first), "shuffle keeps the song playing");
        // the queue page: the song playing marked, one taken out
        m.set_page("queue");
        assert_eq!(m.live().lists["list"].rows.len(), 15);
        m.choose_row(0);
        Program::menu(&mut m, "q_remove");
        assert_eq!(m.queue.len(), 14);
        // a new playlist from the songs chosen, then a song added to it
        m.set_page("songs");
        m.choose_row(0);
        Program::menu(&mut m, "to_pl_new");
        Program::dialog(&mut m, "ok", Some("เพลงโปรด".into()));
        m.set_page("playlists");
        assert_eq!(m.live().lists["list"].rows[0].words, "เพลงโปรด");
        m.set_page("songs");
        m.choose_row(3);
        Program::menu(&mut m, "to_pl_0");
        m.set_page("playlists");
        assert!(m.live().lists["list"].rows[0].more.starts_with("2 เพลง"), "{}", m.live().lists["list"].rows[0].more);
        // kept and given back next time, paused where it was
        Program::closing(&mut m);
        let again = music::Music::open(m.lib.songs[0].path.parent().unwrap().ancestors().find(|a| a.ends_with("home")).unwrap().to_path_buf());
        assert_eq!(again.queue.current_path(), m.queue.current_path());
        assert!(again.live().hidden.contains("pause"), "ready, not playing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The window at 100 % and 200 %: drawn whole, its size the form's, sharp (twice the pixels).
    #[test]
    fn pictures_at_both_scales() {
        let (dir, mut m) = demo_music("pic");
        m.show_playing(1, 61.0);
        let one = phai_ui::drawn::picture_scaled(&mut m, None);
        assert_eq!((one.w, one.h), (980, 640));
        phai_ui::drawn::set_scale(2.0);
        let two = phai_ui::drawn::picture_scaled(&mut m, None);
        phai_ui::drawn::set_scale(1.0);
        assert_eq!((two.w, two.h), (1960, 1280));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
