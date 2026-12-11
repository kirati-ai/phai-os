//! เพลงไผ่'s settings, kept in ~/.config/phai/music.conf: `key = value` a line (a `folder` line
//! for each music folder), `#` lines comments. An unknown key is kept as it was (a newer
//! program's), a bad value is the default; the file is written beside and put in place, so a
//! machine turned off while saving never leaves half of it.

use std::path::{Path, PathBuf};

use crate::queue::Repeat;

/// How loud songs are made alike (ReplayGain).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Leveling {
    #[default]
    Off,
    Track,
    Album,
}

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

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub folders: Vec<PathBuf>,
    /// 0 to 1 (the slider's place).
    pub volume: f32,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// The page shown: songs, albums, artists, folders, queue, playlists.
    pub page: String,
    /// The songs' sort: a column's name and whether from the largest.
    pub sort: String,
    pub desc: bool,
    /// The song playing when it closed, and where in it (seconds).
    pub last_song: Option<PathBuf>,
    pub last_at: f64,
    /// The queue when it closed (the songs' paths), to go on with.
    pub last_queue: Vec<PathBuf>,
    pub resume: bool,
    pub show_art: bool,
    pub leveling: Leveling,
    pub out: Out,
    /// `en` or empty (Thai).
    pub language: String,
    /// Albums shown as a grid of covers (or as a list).
    pub album_grid: bool,
    /// Lines it does not know, kept.
    other: Vec<String>,
}

impl Settings {
    /// The first settings: the person's เพลง and Music folders (those that are there; เพลง when
    /// neither is).
    pub fn first(home: &Path) -> Settings {
        let mut folders: Vec<PathBuf> = ["เพลง", "Music"].iter().map(|f| home.join(f)).filter(|p| p.is_dir()).collect();
        if folders.is_empty() {
            folders.push(home.join("เพลง"));
        }
        Settings {
            folders,
            volume: 0.7,
            muted: false,
            shuffle: false,
            repeat: Repeat::Off,
            page: "songs".into(),
            sort: "artist".into(),
            desc: false,
            last_song: None,
            last_at: 0.0,
            last_queue: Vec::new(),
            resume: true,
            show_art: true,
            leveling: Leveling::Off,
            out: Out::Auto,
            language: String::new(),
            album_grid: true,
            other: Vec::new(),
        }
    }

    /// Where they are kept.
    pub fn file(home: &Path) -> PathBuf {
        home.join(".config/phai/music.conf")
    }

    /// Read from `text`, starting from [`Settings::first`].
    pub fn parse(text: &str, home: &Path) -> Settings {
        let mut s = Settings::first(home);
        let mut folders = Vec::new();
        let mut had_folders = false;
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let Some((k, v)) = l.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let yes = matches!(v, "yes" | "true" | "1" | "on");
            match k {
                "folder" => {
                    had_folders = true;
                    if !v.is_empty() {
                        folders.push(PathBuf::from(v));
                    }
                }
                "folders" if v == "none" => had_folders = true,
                "volume" => s.volume = v.parse::<f32>().ok().filter(|x| x.is_finite()).map(|x| x.clamp(0.0, 1.0)).unwrap_or(s.volume),
                "muted" => s.muted = yes,
                "shuffle" => s.shuffle = yes,
                "repeat" => s.repeat = Repeat::from_name(v),
                "page" => s.page = v.into(),
                "sort" => s.sort = v.into(),
                "descending" => s.desc = yes,
                "last_song" => s.last_song = (!v.is_empty()).then(|| PathBuf::from(v)),
                "last_at" => s.last_at = v.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(0.0),
                "queue" => s.last_queue.push(PathBuf::from(v)),
                "resume" => s.resume = yes,
                "show_art" => s.show_art = yes,
                "leveling" => {
                    s.leveling = match v {
                        "track" => Leveling::Track,
                        "album" => Leveling::Album,
                        _ => Leveling::Off,
                    }
                }
                "output" => {
                    s.out = match v {
                        "server" => Out::Server,
                        "card" => Out::Card,
                        _ => Out::Auto,
                    }
                }
                "language" => s.language = v.into(),
                "album_grid" => s.album_grid = yes,
                _ => s.other.push(l.to_string()),
            }
        }
        if had_folders {
            s.folders = folders;
        }
        s
    }

    pub fn load(home: &Path) -> Settings {
        match std::fs::read_to_string(Settings::file(home)) {
            Ok(t) => Settings::parse(&t, home),
            Err(_) => Settings::first(home),
        }
    }

    pub fn text(&self) -> String {
        let yn = |b: bool| if b { "yes" } else { "no" };
        let mut out = String::from("# เพลงไผ่ · Phai Music: its settings (written by the program; a line a setting)\n");
        if self.folders.is_empty() {
            out.push_str("folders = none\n");
        }
        for f in &self.folders {
            out.push_str(&format!("folder = {}\n", f.display()));
        }
        out.push_str(&format!("volume = {:.3}\nmuted = {}\nshuffle = {}\nrepeat = {}\n", self.volume, yn(self.muted), yn(self.shuffle), self.repeat.name()));
        out.push_str(&format!("page = {}\nsort = {}\ndescending = {}\n", self.page, self.sort, yn(self.desc)));
        out.push_str(&format!("resume = {}\nshow_art = {}\nalbum_grid = {}\n", yn(self.resume), yn(self.show_art), yn(self.album_grid)));
        out.push_str(&format!("leveling = {}\n", match self.leveling {
            Leveling::Off => "off",
            Leveling::Track => "track",
            Leveling::Album => "album",
        }));
        out.push_str(&format!("output = {}\n", match self.out {
            Out::Auto => "auto",
            Out::Server => "server",
            Out::Card => "card",
        }));
        if !self.language.is_empty() {
            out.push_str(&format!("language = {}\n", self.language));
        }
        if let Some(p) = &self.last_song {
            out.push_str(&format!("last_song = {}\nlast_at = {:.1}\n", p.display(), self.last_at));
        }
        // the queue is kept to 10,000 songs (a person's whole library in a queue stays a file of ~1 MB)
        for q in self.last_queue.iter().take(10_000) {
            out.push_str(&format!("queue = {}\n", q.display()));
        }
        for o in &self.other {
            out.push_str(o);
            out.push('\n');
        }
        out
    }

    /// Written in place (beside first, then renamed).
    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        let f = Settings::file(home);
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        let part = f.with_extension("conf.part");
        std::fs::write(&part, self.text())?;
        std::fs::rename(&part, &f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_read_back() {
        let home = std::env::temp_dir().join(format!("phai-music-set-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("Music")).unwrap();
        let first = Settings::first(&home);
        assert_eq!(first.folders, [home.join("Music")], "the folder that is there");
        let mut s = first.clone();
        s.folders.push(PathBuf::from("/media/usb/เพลงไทย"));
        s.volume = 0.25;
        s.repeat = Repeat::One;
        s.leveling = Leveling::Album;
        s.last_song = Some(PathBuf::from("/m/ไผ่.flac"));
        s.last_at = 61.5;
        s.last_queue = vec![PathBuf::from("/m/ไผ่.flac"), PathBuf::from("/m/b.ogg")];
        s.other.push("future = thing".into());
        s.save(&home).unwrap();
        assert_eq!(Settings::load(&home), s);
        // nonsense values: the defaults
        let bad = Settings::parse("volume = loud\nlast_at = -5\nrepeat = sometimes\nno equals here\n", &home);
        assert_eq!((bad.volume, bad.last_at, bad.repeat), (0.7, 0.0, Repeat::Off));
        // every folder taken off stays so
        let mut none = s.clone();
        none.folders.clear();
        assert!(Settings::parse(&none.text(), &home).folders.is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }
}
