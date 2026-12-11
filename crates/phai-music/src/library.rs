//! The library: every song in the person's music folders, read in the background so the window
//! never waits, kept in a cache so the next start shows it at once, and looked at by songs,
//! albums, artists and folders.
//!
//! Made for fifty thousand songs and more: the scan walks the folders once (a folder reached twice
//! through a link is not walked again), reads only a song's head and only when its size or time
//! changed since the cache, and sends what it found in batches; grouping is one pass with a hash
//! map, sorting is n log n on keys made once, a search is one pass over words made once. Nothing
//! here grows as the square of the songs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use crate::tags::{self, Format, Tags};

/// A song of the library.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub path: PathBuf,
    pub size: u64,
    /// When the file was last changed (seconds since 1970): a changed file is read again.
    pub mtime: u64,
    pub tags: Tags,
    /// Its words, small letters, to search in (title, artist, album, genre, year, file name).
    pub words: String,
}

impl Song {
    pub fn new(path: PathBuf, size: u64, mtime: u64, tags: Tags) -> Song {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let words = format!("{}\n{}\n{}\n{}\n{}\n{}\n{}", tags.title, tags.artist, tags.album, tags.album_artist, tags.genre, tags.year, name).to_lowercase();
        Song { path, size, mtime, tags, words }
    }

    /// The artist an album is filed under: its album artist, else its artist.
    pub fn album_artist(&self) -> &str {
        if self.tags.album_artist.trim().is_empty() {
            self.tags.artist.trim()
        } else {
            self.tags.album_artist.trim()
        }
    }

    /// Whether every word of `query` (small letters, split by spaces) is in it.
    pub fn matches(&self, query: &[String]) -> bool {
        query.iter().all(|q| self.words.contains(q.as_str()))
    }
}

/// The words of a search: small letters, split by spaces.
pub fn query(typed: &str) -> Vec<String> {
    typed.to_lowercase().split_whitespace().map(str::to_string).collect()
}

/// A group of songs: an album, an artist or a folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// What it is to the program (the album's artist and name, the artist, the folder's path).
    pub key: String,
    pub name: String,
    /// A second line: an album's artist and year, an artist's albums.
    pub more: String,
    /// Its songs (indices into the library), in their order (disc, track, title).
    pub songs: Vec<usize>,
    pub seconds: f64,
}

/// What the library is grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Album,
    Artist,
    Folder,
}

/// The songs of the library, by their place in `songs`; a path finds its song in one step.
#[derive(Debug, Default)]
pub struct Library {
    pub songs: Vec<Song>,
    at: HashMap<PathBuf, usize>,
    /// Changed each time a song comes, changes or goes (the views are made again only then).
    pub version: u64,
}

/// Words for a song without an artist or an album, as Windows' players say "Unknown artist".
pub const NO_ARTIST: &str = "ไม่ทราบศิลปิน";
pub const NO_ALBUM: &str = "ไม่ทราบอัลบั้ม";

impl Library {
    pub fn get(&self, path: &Path) -> Option<&Song> {
        self.at.get(path).map(|&i| &self.songs[i])
    }

    pub fn len(&self) -> usize {
        self.songs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.songs.is_empty()
    }

    /// A song added, or put in place of the one at its path.
    pub fn put(&mut self, s: Song) {
        match self.at.get(&s.path) {
            Some(&i) => {
                if self.songs[i] != s {
                    self.songs[i] = s;
                    self.version += 1;
                }
            }
            None => {
                self.at.insert(s.path.clone(), self.songs.len());
                self.songs.push(s);
                self.version += 1;
            }
        }
    }

    /// The songs whose paths are not in `keep` taken out (a scan ended: those files are gone).
    /// What was taken.
    pub fn keep_only(&mut self, keep: &HashSet<PathBuf>) -> usize {
        let before = self.songs.len();
        self.songs.retain(|s| keep.contains(&s.path));
        if self.songs.len() != before {
            self.reindex();
        }
        before - self.songs.len()
    }

    /// The songs under `folder` taken out (a folder taken off the list).
    pub fn forget_under(&mut self, folder: &Path) {
        let before = self.songs.len();
        self.songs.retain(|s| !s.path.starts_with(folder));
        if self.songs.len() != before {
            self.reindex();
        }
    }

    fn reindex(&mut self) {
        self.at = self.songs.iter().enumerate().map(|(i, s)| (s.path.clone(), i)).collect();
        self.version += 1;
    }

    /// The library grouped by albums, artists or folders: each group's songs in album order, the
    /// groups by name (Thai and English as people sort them: small letters first compared).
    pub fn groups(&self, by: By) -> Vec<Group> {
        let mut at: HashMap<String, usize> = HashMap::new();
        let mut out: Vec<Group> = Vec::new();
        for (i, s) in self.songs.iter().enumerate() {
            let (key, name) = match by {
                By::Album => {
                    let album = if s.tags.album.trim().is_empty() { NO_ALBUM } else { s.tags.album.trim() };
                    let artist = if s.album_artist().is_empty() { NO_ARTIST } else { s.album_artist() };
                    (format!("{}\u{1}{}", artist.to_lowercase(), album.to_lowercase()), album.to_string())
                }
                By::Artist => {
                    let a = if s.tags.artist.trim().is_empty() { NO_ARTIST } else { s.tags.artist.trim() };
                    (a.to_lowercase(), a.to_string())
                }
                By::Folder => {
                    let d = s.path.parent().unwrap_or(Path::new("/"));
                    (d.to_string_lossy().into_owned(), d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.to_string_lossy().into_owned()))
                }
            };
            let g = *at.entry(key.clone()).or_insert_with(|| {
                out.push(Group { key, name, more: String::new(), songs: Vec::new(), seconds: 0.0 });
                out.len() - 1
            });
            out[g].songs.push(i);
            out[g].seconds += s.tags.seconds;
        }
        for g in &mut out {
            self.album_order(&mut g.songs);
            let first = &self.songs[g.songs[0]];
            g.more = match by {
                By::Album => {
                    let artist = if first.album_artist().is_empty() { NO_ARTIST } else { first.album_artist() };
                    if first.tags.year.is_empty() {
                        artist.to_string()
                    } else {
                        format!("{artist} · {}", first.tags.year)
                    }
                }
                By::Artist => {
                    let albums: HashSet<&str> = g.songs.iter().map(|&i| self.songs[i].tags.album.trim()).collect();
                    format!("{} อัลบั้ม · {} เพลง", albums.len(), g.songs.len())
                }
                By::Folder => first.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            };
        }
        out.sort_by_cached_key(|g| (g.name.to_lowercase(), g.key.clone()));
        out
    }

    /// Songs put in album order: disc, track, then title.
    pub fn album_order(&self, v: &mut [usize]) {
        v.sort_by_cached_key(|&i| {
            let t = &self.songs[i].tags;
            (t.disc, t.track, t.title.to_lowercase())
        });
    }

    /// Songs sorted by `by` (from the largest when `desc`); equal ones keep album order.
    pub fn sort(&self, v: &mut [usize], by: SortBy, desc: bool) {
        // keys made once (n log n compares of ready keys)
        let mut keyed: Vec<(SortKey, usize)> = v.iter().map(|&i| (self.key(i, by), i)).collect();
        keyed.sort_by(|a, b| {
            let o = a.0.cmp(&b.0);
            if desc {
                o.reverse()
            } else {
                o
            }
        });
        for (slot, (_, i)) in v.iter_mut().zip(keyed) {
            *slot = i;
        }
    }

    fn key(&self, i: usize, by: SortBy) -> SortKey {
        let s = &self.songs[i];
        let t = &s.tags;
        let album = (s.album_artist().to_lowercase(), t.album.to_lowercase(), t.disc, t.track, t.title.to_lowercase());
        match by {
            SortBy::Title => SortKey::Words(t.title.to_lowercase(), album.1.clone()),
            SortBy::Artist => SortKey::Words(t.artist.to_lowercase(), format!("{}\u{1}{:04}{:04}", album.1, album.2, album.3)),
            SortBy::Album => SortKey::Words(t.album.to_lowercase(), format!("{:04}{:04}{}", album.2, album.3, album.4)),
            SortBy::Length => SortKey::Number((t.seconds * 1000.0) as u64, album.4),
            SortBy::Year => SortKey::Words(t.year.clone(), format!("{}\u{1}{:04}{:04}", album.1, album.2, album.3)),
            SortBy::Genre => SortKey::Words(t.genre.to_lowercase(), album.4),
            SortBy::Added => SortKey::Number(s.mtime, album.4),
            SortBy::Track => SortKey::Words(format!("{}\u{1}{}", album.0, album.1), format!("{:04}{:04}{}", album.2, album.3, album.4)),
        }
    }

}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum SortKey {
    Words(String, String),
    Number(u64, String),
}

/// What the songs are sorted by (the details view's columns, and the sort menu).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Title,
    Artist,
    Album,
    Length,
    Year,
    Genre,
    Added,
    /// Album order: album, disc, track.
    Track,
}

impl SortBy {
    pub const ALL: [SortBy; 8] = [SortBy::Title, SortBy::Artist, SortBy::Album, SortBy::Length, SortBy::Year, SortBy::Genre, SortBy::Added, SortBy::Track];

    pub fn name(self) -> &'static str {
        match self {
            SortBy::Title => "title",
            SortBy::Artist => "artist",
            SortBy::Album => "album",
            SortBy::Length => "length",
            SortBy::Year => "year",
            SortBy::Genre => "genre",
            SortBy::Added => "added",
            SortBy::Track => "track",
        }
    }

    pub fn from_name(s: &str) -> Option<SortBy> {
        SortBy::ALL.into_iter().find(|b| b.name() == s)
    }
}

/// What the scan tells the window.
#[derive(Debug)]
pub enum Found {
    /// Songs read (new or changed), a batch at a time.
    Songs(Vec<Song>),
    /// How many files it has looked at so far.
    Walking(usize),
    /// Files it could not read: (path, why).
    Skipped(Vec<(PathBuf, String)>),
    /// It ended: every song path it saw (the rest are gone), and the folders it could not open.
    Done { seen: HashSet<PathBuf>, missing: Vec<PathBuf> },
}

/// Whether a file's name is one of the sound files listed (played or not yet).
pub fn is_song(p: &Path) -> bool {
    Format::of_name(p).is_some()
}

/// A file's size and change time.
pub fn stamp(p: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    Some((m.len(), t))
}

/// How many songs go together to the window (the window takes them between frames).
const BATCH: usize = 400;

/// Walks `folders` and reads every song whose size or time is not the one `known` has, telling
/// `tx` as it goes; stops soon after `stop` is set. Run on a thread of its own.
pub fn scan(folders: &[PathBuf], known: HashMap<PathBuf, (u64, u64)>, tx: Sender<Found>, stop: Arc<AtomicBool>) {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut walked: HashSet<PathBuf> = HashSet::new();
    let mut missing = Vec::new();
    let mut batch = Vec::new();
    let mut skipped = Vec::new();
    let mut looked = 0usize;
    for top in folders {
        if !top.is_dir() {
            missing.push(top.clone());
            continue;
        }
        let mut stack = vec![top.clone()];
        while let Some(dir) = stack.pop() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            // a folder reached again through a link (or a link to a folder above it) is not walked twice
            let real = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            if !walked.insert(real) {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let mut files: Vec<PathBuf> = Vec::new();
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name();
                // hidden folders and files (.Trash, .cache) are not music
                if name.to_string_lossy().starts_with('.') {
                    continue;
                }
                let is_dir = e.file_type().map(|t| t.is_dir() || (t.is_symlink() && p.is_dir())).unwrap_or(false);
                if is_dir {
                    stack.push(p);
                } else if is_song(&p) {
                    files.push(p);
                }
            }
            files.sort();
            for p in files {
                looked += 1;
                if looked % 500 == 0 {
                    let _ = tx.send(Found::Walking(looked));
                }
                let Some((size, mtime)) = stamp(&p) else { continue };
                seen.insert(p.clone());
                if known.get(&p) == Some(&(size, mtime)) {
                    continue;
                }
                match tags::read(&p) {
                    Ok(t) => batch.push(Song::new(p, size, mtime, t)),
                    Err(why) => skipped.push((p, why)),
                }
                if batch.len() >= BATCH {
                    if tx.send(Found::Songs(std::mem::take(&mut batch))).is_err() {
                        return;
                    }
                }
            }
        }
    }
    if !batch.is_empty() {
        let _ = tx.send(Found::Songs(batch));
    }
    if !skipped.is_empty() {
        let _ = tx.send(Found::Skipped(skipped));
    }
    let _ = tx.send(Found::Done { seen, missing });
}

/// The cache's first line: a newer program's or a damaged cache is not read (scanned again).
const CACHE_HEAD: &str = "phai-music library 1";

/// The library written to the cache: a line a song, its fields between tabs (tabs and new lines
/// in a tag made spaces).
pub fn save_cache(path: &Path, songs: &[Song]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let opt = |v: Option<f32>| v.map(|x| x.to_string()).unwrap_or_default();
    let mut out = String::with_capacity(songs.len() * 160);
    out.push_str(CACHE_HEAD);
    out.push('\n');
    for s in songs {
        let t = &s.tags;
        let fields = [
            clean(&s.path.to_string_lossy()),
            s.size.to_string(),
            s.mtime.to_string(),
            clean(&t.title),
            clean(&t.artist),
            clean(&t.album),
            clean(&t.album_artist),
            clean(&t.genre),
            clean(&t.year),
            t.track.to_string(),
            t.disc.to_string(),
            format!("{:.3}", t.seconds),
            t.rate.to_string(),
            t.channels.to_string(),
            t.bits.to_string(),
            t.format.name().to_string(),
            opt(t.gain_track),
            opt(t.gain_album),
            opt(t.peak_track),
            opt(t.peak_album),
            if t.art { "1".into() } else { "0".into() },
        ];
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    // written beside, then put in place: a cut-off write never leaves half a cache
    let part = path.with_extension("part");
    std::fs::write(&part, out)?;
    std::fs::rename(&part, path)
}

/// The cache read: the songs as they were (an empty list for a missing or foreign cache).
pub fn load_cache(path: &Path) -> Vec<Song> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut lines = text.lines();
    if lines.next() != Some(CACHE_HEAD) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for l in lines {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 21 {
            continue;
        }
        let num = |s: &str| s.parse::<u64>().unwrap_or(0);
        let fmt = match f[15] {
            "FLAC" => Format::Flac,
            "Ogg Vorbis" => Format::Vorbis,
            "WAV" => Format::Wav,
            "MP3" => Format::Mp3,
            "Opus" => Format::Opus,
            // before MP4 had a name of its own, .m4a was cached as AAC
            "AAC" => Format::of_name(Path::new(f[0])).filter(|k| *k == Format::M4a).unwrap_or(Format::Aac),
            "M4A" => Format::M4a,
            _ => Format::Other,
        };
        let t = Tags {
            title: f[3].into(),
            artist: f[4].into(),
            album: f[5].into(),
            album_artist: f[6].into(),
            genre: f[7].into(),
            year: f[8].into(),
            track: num(f[9]) as u32,
            disc: num(f[10]) as u32,
            seconds: f[11].parse().unwrap_or(0.0),
            rate: num(f[12]) as u32,
            channels: num(f[13]) as u32,
            bits: num(f[14]) as u32,
            format: fmt,
            gain_track: f[16].parse().ok(),
            gain_album: f[17].parse().ok(),
            peak_track: f[18].parse().ok(),
            peak_album: f[19].parse().ok(),
            art: f[20] == "1",
        };
        out.push(Song::new(PathBuf::from(f[0]), num(f[1]), num(f[2]), t));
    }
    out
}

/// A length as people read it: `3:07`, `1:02:05`.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A long length in words: `2 ชั่วโมง 5 นาที`, `48 นาที` (English: `2 hr 5 min`).
pub fn long_time(seconds: f64, english: bool) -> String {
    // under a minute in seconds, so a short sound is not "0 minutes"
    if seconds > 0.0 && seconds < 59.5 {
        let s = (seconds.round() as u64).max(1);
        return if english { format!("{s} sec") } else { format!("{s} วินาที") };
    }
    let m = (seconds / 60.0).round() as u64;
    match (m / 60, m % 60, english) {
        (0, m, false) => format!("{m} นาที"),
        (h, 0, false) => format!("{h} ชั่วโมง"),
        (h, m, false) => format!("{h} ชั่วโมง {m} นาที"),
        (0, m, true) => format!("{m} min"),
        (h, 0, true) => format!("{h} hr"),
        (h, m, true) => format!("{h} hr {m} min"),
    }
}

/// A count with its thousands set apart: `50,000`.
pub fn count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(path: &str, title: &str, artist: &str, album: &str, track: u32, secs: f64) -> Song {
        Song::new(PathBuf::from(path), 1, 1, Tags { title: title.into(), artist: artist.into(), album: album.into(), track, seconds: secs, format: Format::Flac, ..Tags::default() })
    }

    /// The demo folder scanned: every song read once, the damaged one listed by its name, the
    /// second scan reads nothing again (all known), a song deleted goes at the end of the scan.
    #[test]
    fn a_folder_scanned_twice() {
        let dir = std::env::temp_dir().join(format!("phai-music-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let n = crate::demo::write(&dir).unwrap();
        // a link back to its own top: walked once
        #[cfg(unix)]
        let _ = std::os::unix::fs::symlink(&dir, dir.join("loop"));
        std::fs::write(dir.join("notes.txt"), "not music").unwrap();
        let run = |known: HashMap<PathBuf, (u64, u64)>| {
            let (tx, rx) = std::sync::mpsc::channel();
            scan(std::slice::from_ref(&dir), known, tx, Arc::new(AtomicBool::new(false)));
            let mut lib = Library::default();
            let mut seen = HashSet::new();
            let mut read = 0;
            for f in rx {
                match f {
                    Found::Songs(v) => {
                        read += v.len();
                        v.into_iter().for_each(|s| lib.put(s));
                    }
                    Found::Done { seen: s, .. } => seen = s,
                    _ => {}
                }
            }
            (lib, seen, read)
        };
        let (lib, seen, read) = run(HashMap::new());
        assert_eq!(read, n);
        assert_eq!(seen.len(), n);
        let albums = lib.groups(By::Album);
        let names: Vec<&str> = albums.iter().map(|g| g.name.as_str()).collect();
        assert!(names.contains(&"ฤดูหนาว") && names.contains(&"Green Hours") && names.contains(&NO_ALBUM), "{names:?}");
        let winter = albums.iter().find(|g| g.name == "ฤดูหนาว").unwrap();
        let tracks: Vec<u32> = winter.songs.iter().map(|&i| lib.songs[i].tags.track).collect();
        // the damaged copy of track 2 is there too: its tags are whole, only its sound is cut
        assert_eq!(tracks, [1, 2, 2, 3, 4], "album order");
        assert!(winter.more.starts_with("วงใบไผ่"));
        let known: HashMap<PathBuf, (u64, u64)> = lib.songs.iter().map(|s| (s.path.clone(), (s.size, s.mtime))).collect();
        let (_, seen2, read2) = run(known);
        assert_eq!(read2, 0, "nothing read again");
        assert_eq!(seen2.len(), n);
        // a song deleted: gone after the scan
        let mut lib = lib;
        let gone = lib.songs[0].path.clone();
        std::fs::remove_file(&gone).unwrap();
        let (_, seen3, _) = run(HashMap::new());
        assert_eq!(lib.keep_only(&seen3), 1);
        assert!(lib.get(&gone).is_none() && lib.len() == n - 1);
        // the cache keeps it all, Thai whole
        let cache = dir.join("cache.tsv");
        save_cache(&cache, &lib.songs).unwrap();
        let back = load_cache(&cache);
        assert_eq!(back, lib.songs);
        std::fs::write(&cache, "something else\nx").unwrap();
        assert!(load_cache(&cache).is_empty(), "a foreign cache is not read");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fifty thousand songs: grouped, sorted and searched in a moment, one pass each.
    #[test]
    fn fifty_thousand_songs() {
        let mut lib = Library::default();
        for i in 0..50_000 {
            let (artist, album) = (i % 4000 % 700, i % 4000);
            let s = song(&format!("/m/{artist}/{album}/{i}.flac"), &format!("เพลง {i}"), &format!("ศิลปิน {artist}"), &format!("อัลบั้ม {}", i % 4000), (i % 12) as u32 + 1, 180.0 + (i % 60) as f64);
            lib.put(s);
        }
        let t = std::time::Instant::now();
        let albums = lib.groups(By::Album);
        let artists = lib.groups(By::Artist);
        let folders = lib.groups(By::Folder);
        let mut all: Vec<usize> = (0..lib.len()).collect();
        lib.sort(&mut all, SortBy::Artist, false);
        lib.sort(&mut all, SortBy::Length, true);
        let q = query("เพลง 4999");
        let found: Vec<usize> = (0..lib.len()).filter(|&i| lib.songs[i].matches(&q)).collect();
        let took = t.elapsed();
        assert_eq!(albums.len(), 4000);
        assert_eq!(artists.len(), 700);
        assert_eq!(folders.len(), 4000);
        // 4999, 14999 ... 44999 and 49990 ... 49999: every word found anywhere in each
        assert!(found.contains(&4999) && found.len() == 15, "{}", found.len());
        assert!(lib.songs[all[0]].tags.seconds >= lib.songs[all[49_999]].tags.seconds);
        // generous for a debug build on a slow machine; a release build is far faster
        assert!(took.as_secs_f32() < 20.0, "{took:?}");
        eprintln!("50,000 songs: grouped three ways, sorted twice, searched in {took:?}");
    }

    #[test]
    fn sorting_and_words() {
        let mut lib = Library::default();
        lib.put(song("/a", "ข", "ก", "อ", 2, 60.0));
        lib.put(song("/b", "ก", "ข", "อ", 1, 300.0));
        lib.put(song("/c", "B", "a", "", 0, 10.0));
        let mut v = vec![0, 1, 2];
        lib.sort(&mut v, SortBy::Title, false);
        assert_eq!(v, [2, 1, 0]);
        lib.sort(&mut v, SortBy::Length, true);
        assert_eq!(v, [1, 0, 2]);
        let q = query("  ข  ");
        assert_eq!((0..lib.len()).filter(|&i| lib.songs[i].matches(&q)).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(clock(187.4), "3:07");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(long_time(7500.0, false), "2 ชั่วโมง 5 นาที");
        assert_eq!((long_time(2.0, false), long_time(0.2, true), long_time(0.0, false)), ("2 วินาที".to_string(), "1 sec".to_string(), "0 นาที".to_string()));
        assert_eq!(count(50_000), "50,000");
        assert_eq!(count(999), "999");
        // a song changed in place keeps its index; the same song again changes nothing
        let v0 = lib.version;
        lib.put(song("/a", "ข", "ก", "อ", 2, 60.0));
        assert_eq!(lib.version, v0);
        lib.put(song("/a", "ใหม่", "ก", "อ", 2, 60.0));
        assert_eq!((lib.songs[0].path.as_path(), lib.songs[0].tags.title.as_str()), (Path::new("/a"), "ใหม่"));
        lib.forget_under(Path::new("/b"));
        assert_eq!(lib.len(), 2);
        assert_eq!(lib.songs[1].path, Path::new("/c"));
        assert!(lib.get(Path::new("/c")).is_some() && lib.get(Path::new("/b")).is_none());
    }
}
