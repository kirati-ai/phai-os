//! Playlists: M3U and M3U8 files, read and written. M3U is a list of paths a line, `#` lines
//! comments; Extended M3U adds `#EXTM3U` first and `#EXTINF:seconds,Artist - Title` before a
//! path; M3U8 is the same in UTF-8 (RFC 8216 4.1 names the extension and the encoding; the
//! playlist lines are Winamp's own format, which every player reads).
//!
//! A person's playlists are kept as M3U8 files in ~/.config/phai/music-playlists, one a playlist,
//! its name the file's name, so they open in any other player too.

use std::path::{Path, PathBuf};

use crate::tags::text_8bit;

/// A playlist read: its songs (paths made whole) and what `#EXTINF` said of each.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Playlist {
    pub name: String,
    pub file: PathBuf,
    pub songs: Vec<PathBuf>,
}

/// `%20` and its kin in a `file://` address made letters again.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The paths of an M3U or M3U8 text, each made whole from `base` (the playlist's folder) when it
/// is not: `file://` addresses, Windows' `\`, a UTF-8 mark at the start, Windows' line ends.
pub fn parse(text: &str, base: &Path) -> Vec<PathBuf> {
    let text = text.trim_start_matches('\u{feff}');
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let l = if let Some(rest) = l.strip_prefix("file://") {
            // file:///home/x or file://localhost/home/x
            let rest = rest.strip_prefix("localhost").unwrap_or(rest);
            unescape(rest)
        } else if l.contains("://") {
            // a web address: not a file here
            continue;
        } else {
            l.to_string()
        };
        let l = l.replace('\\', "/");
        let p = PathBuf::from(&l);
        // a Windows drive's path (C:/Music/x.flac) cannot be here: its file name is looked for beside
        let p = if l.len() > 2 && l.as_bytes()[1] == b':' && cfg!(unix) { base.join(Path::new(&l).file_name().unwrap_or_default()) } else if p.has_root() { p } else { base.join(p) };
        out.push(p);
    }
    out
}

/// A playlist file read (M3U in UTF-8, or in Thai's TIS-620 or Latin-1 when it is not UTF-8).
pub fn read(file: &Path) -> std::io::Result<Playlist> {
    let bytes = std::fs::read(file)?;
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => text_8bit(e.as_bytes()),
    };
    let base = file.parent().unwrap_or(Path::new("."));
    Ok(Playlist { name: name_of(file), file: file.to_path_buf(), songs: parse(&text, base) })
}

/// A playlist's name: its file's name without `.m3u8`.
pub fn name_of(file: &Path) -> String {
    file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// One song's line pair: what `#EXTINF` says and its path.
pub struct Line<'a> {
    pub path: &'a Path,
    pub seconds: f64,
    pub artist: &'a str,
    pub title: &'a str,
}

/// An M3U8 text: `#EXTM3U`, then each song's `#EXTINF` and its path (relative to `base` when the
/// song is under it, so a folder of music and its playlist move together).
pub fn write_text(lines: &[Line], base: &Path) -> String {
    let mut out = String::from("#EXTM3U\n");
    for l in lines {
        let who = match (l.artist.is_empty(), l.title.is_empty()) {
            (true, _) => l.title.to_string(),
            (false, true) => l.artist.to_string(),
            (false, false) => format!("{} - {}", l.artist, l.title),
        };
        out.push_str(&format!("#EXTINF:{},{}\n", l.seconds.round() as i64, who.replace(['\n', '\r'], " ")));
        let p = l.path.strip_prefix(base).unwrap_or(l.path);
        out.push_str(&p.to_string_lossy());
        out.push('\n');
    }
    out
}

/// Where a person's playlists are kept.
pub fn folder(home: &Path) -> PathBuf {
    home.join(".config/phai/music-playlists")
}

/// A name made safe as a file's name (no `/`, no NUL, not empty, not `.` or `..`, at most 120
/// letters).
pub fn safe_name(name: &str) -> String {
    let s: String = name.trim().chars().map(|c| if c == '/' || c == '\\' || c == '\0' || c.is_control() { '-' } else { c }).take(120).collect();
    let s = s.trim().to_string();
    if s.is_empty() || s == "." || s == ".." {
        "เพลย์ลิสต์".into()
    } else {
        s
    }
}

/// The playlists in `dir`, by name.
pub fn all(dir: &Path) -> Vec<Playlist> {
    let mut v: Vec<Playlist> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("m3u8") || x.eq_ignore_ascii_case("m3u")))
                .filter_map(|p| read(&p).ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.name.to_lowercase());
    v
}

/// The file a new playlist named `name` goes in: `name.m3u8`, or `name 2.m3u8`... when taken.
pub fn new_file(dir: &Path, name: &str) -> PathBuf {
    let base = safe_name(name);
    let first = dir.join(format!("{base}.m3u8"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| dir.join(format!("{base} {n}.m3u8"))).find(|p| !p.exists()).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m3u_of_every_kind() {
        let base = Path::new("/home/p/เพลง");
        let text = "\u{feff}#EXTM3U\r\n#EXTINF:187,วงใบไผ่ - หมอก\r\nวงใบไผ่/ฤดูหนาว/02 หมอก.flac\r\n\r\n/abs/x.ogg\nfile:///home/p/%E0%B9%84%E0%B8%9C%E0%B9%88.flac\nhttp://radio.example/stream\n..\\up\\y.wav\n# a comment\n";
        let p = parse(text, base);
        assert_eq!(p, [base.join("วงใบไผ่/ฤดูหนาว/02 หมอก.flac"), PathBuf::from("/abs/x.ogg"), PathBuf::from("/home/p/ไผ่.flac"), base.join("../up/y.wav")]);
    }

    #[test]
    fn written_and_read_back() {
        let dir = std::env::temp_dir().join(format!("phai-music-pl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("ศิลปิน/เพลง ก.flac");
        let b = PathBuf::from("/elsewhere/song.ogg");
        let text = write_text(&[Line { path: &a, seconds: 61.6, artist: "ศิลปิน", title: "เพลง ก" }, Line { path: &b, seconds: 3.0, artist: "", title: "song" }], &dir);
        assert!(text.starts_with("#EXTM3U\n#EXTINF:62,ศิลปิน - เพลง ก\nศิลปิน/เพลง ก.flac\n"), "{text}");
        let f = new_file(&dir, "เพลงโปรด/ของฉัน");
        assert_eq!(f.file_name().unwrap(), "เพลงโปรด-ของฉัน.m3u8");
        std::fs::write(&f, &text).unwrap();
        assert_eq!(new_file(&dir, "เพลงโปรด/ของฉัน").file_name().unwrap(), "เพลงโปรด-ของฉัน 2.m3u8");
        let back = read(&f).unwrap();
        assert_eq!(back.name, "เพลงโปรด-ของฉัน");
        assert_eq!(back.songs, [a, b]);
        // an old M3U in TIS-620
        std::fs::write(dir.join("old.m3u"), [0xE4, 0xBC, 0xE8, b'.', b'm', b'p', b'3', b'\n']).unwrap();
        let old = read(&dir.join("old.m3u")).unwrap();
        assert_eq!(old.songs, [dir.join("ไผ่.mp3")]);
        assert_eq!(all(&dir).len(), 2);
        assert_eq!(safe_name("  "), "เพลย์ลิสต์");
        assert_eq!(safe_name(".."), "เพลย์ลิสต์");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
