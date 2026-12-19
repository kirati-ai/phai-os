//! What ไฟล์ knows of files, apart from its window: a folder read, each entry's kind in Thai and
//! its icon, sizes and dates as people read them, names sorted as a Thai dictionary and Explorer
//! sort them, the person's places, the drives, the trash (freedesktop.org's Trash specification
//! 1.0) and the work that takes a while (copy, move, to the trash, delete) on its own thread, telling
//! what it is doing as it goes.
//!
//! "What if" (the owner, 2026-12-06), each answered here and tested where it can be:
//! a folder of a hundred thousand files (read once, sorted in n log n, never compared pairwise
//! again); a name in Thai, with spaces, very long, starting with a dot (hidden), or not UTF-8 (shown
//! with its bad bytes replaced, its path kept as bytes); a link to a folder that leads back to
//! itself (never followed: a link is copied as a link, searched as a file); a folder copied into
//! itself (refused before anything is written); a name already there (replace, skip, or keep both
//! as "ชื่อ (2)"); the same folder pasted into (a copy beside it, "ชื่อ - สำเนา"); another drive
//! (a move is a copy, then the original removed only when every byte arrived); a file of more
//! than 4 GB (copied in chunks, sizes in u64); a drive pulled out or full in the middle (the work
//! stops, says what happened and which file, removes the half-written file); no permission
//! (said by name, the rest goes on); a file that changes while the folder is shown (the folder's
//! own time is watched and it is read again).

use std::cmp::Ordering;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// One thing in a folder.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    /// Its name as shown (bad UTF-8 replaced).
    pub name: String,
    pub path: PathBuf,
    pub dir: bool,
    /// A symbolic link (shown as what it points to, never followed when copying or searching).
    pub link: bool,
    /// Bytes (0 for a folder).
    pub size: u64,
    /// Seconds since 1970 it was last changed (0: not known).
    pub modified: i64,
    /// Hidden: a name starting with a dot.
    pub hidden: bool,
    /// Seconds since 1970 it was made (0: not known; the คอลัมน์ วันที่สร้าง).
    pub made: i64,
    /// Whose it is, and its Linux bits (the คอลัมน์ เจ้าของ and สิทธิ์; 0 where they are not known).
    pub uid: u32,
    pub mode: u32,
}

impl Entry {
    /// What it is, in Thai, and the icon it is drawn with.
    pub fn kind(&self) -> Kind {
        kind_of(&self.name, self.dir)
    }
}

/// The entry of `path` as it is now.
pub fn entry(path: &Path) -> io::Result<Entry> {
    let lm = fs::symlink_metadata(path)?;
    let link = lm.file_type().is_symlink();
    // a link is shown as what it points to (a link to a folder opens as a folder); a broken one
    // as a file
    let m = if link { fs::metadata(path).unwrap_or(lm) } else { lm };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
    let secs = |t: io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (modified, made) = (secs(m.modified()), secs(m.created()));
    #[cfg(unix)]
    let (uid, mode) = {
        use std::os::unix::fs::MetadataExt;
        (m.uid(), m.mode())
    };
    #[cfg(not(unix))]
    let (uid, mode) = (0, 0);
    Ok(Entry { hidden: name.starts_with('.'), dir: m.is_dir(), link, size: if m.is_dir() { 0 } else { m.len() }, modified, made, uid, mode, name, path: path.to_path_buf() })
}

/// Everything in folder `dir` (hidden ones too: the window chooses), in no order. Entries that
/// vanish while it is read are left out; one that cannot be read is shown with what is known.
pub fn read_dir(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for d in fs::read_dir(dir)? {
        let Ok(d) = d else { continue };
        match entry(&d.path()) {
            // what the person may not open is not shown (a link that leads nowhere is still shown)
            Ok(e) if !e.link || e.path.exists() => {
                if may_open(&e.path, e.dir) {
                    out.push(e);
                }
            }
            Ok(e) => out.push(e),
            Err(_) => {
                let name = d.file_name().to_string_lossy().into_owned();
                out.push(Entry { hidden: name.starts_with('.'), name, path: d.path(), ..Entry::default() });
            }
        }
    }
    Ok(out)
}

/// What a file is: its kind in Thai (as Explorer's Type column), its colour icon (assets/apps)
/// and the program that opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    pub words: &'static str,
    pub icon: &'static str,
    pub opener: Opener,
    /// A picture: shown as its own small copy in the icon views.
    pub picture: bool,
}

/// The program a kind opens in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opener {
    Folder,
    /// ดูรูป (phai-view).
    View,
    /// สมุดจด (phai-notes).
    Notes,
    /// Office: Phai Office's เอกสารไผ่, ตารางไผ่, แสดงไผ่; LibreOffice where they are missing.
    Writer,
    Calc,
    Impress,
    /// The web browser (PDF, web pages).
    Web,
    /// Films: วิดีโอไผ่ (phai-player), mpv where it is missing (and the sounds เพลงไผ่ cannot play yet).
    Media,
    /// เพลงไผ่ (phai-music): songs and playlists.
    Music,
    /// A Windows program (phai-win).
    Windows,
    /// ฟอนต์ (phai-font-manager): looked at and installed.
    Font,
    /// Nothing known yet.
    None,
}

/// The programs that open what `o` opens, in order: Phai's own first, then a temporary one
/// (decision 38), each with its arguments before the file's path.
pub fn openers(o: Opener) -> &'static [(&'static str, &'static [&'static str])] {
    match o {
        Opener::View => &[("phai-view", &[])],
        Opener::Notes => &[("phai-notes", &[])],
        Opener::Writer => &[("phai-docs", &[]), ("phai-bai", &[]), ("libreoffice", &["--writer"])],
        Opener::Calc => &[("phai-sheet", &[]), ("phai-plong", &[]), ("libreoffice", &["--calc"])],
        Opener::Impress => &[("phai-show", &[]), ("phai-khlui", &[]), ("libreoffice", &["--impress"])],
        Opener::Web => &[("phai-browser", &[]), ("firefox-esr", &[]), ("firefox", &[])],
        Opener::Music => &[("phai-music", &[])],
        Opener::Media => &[("phai-player", &[]), ("mpv", &["--force-window", "--player-operation-mode=pseudo-gui"])],
        // `phai-win open FILE`: the Thai window (phai-win without `open` only prints its usage)
        Opener::Windows => &[("phai-win", &["open"])],
        Opener::Font => &[("phai-font-manager", &[])],
        Opener::Folder | Opener::None => &[],
    }
}

/// The program people are told they need when none of `openers(o)` is on the machine (Thai first).
pub fn opener_name(o: Opener) -> &'static str {
    match o {
        Opener::View => "ดูรูป · Pictures",
        Opener::Notes => "สมุดจด · Notes",
        Opener::Writer => "เอกสารไผ่ · Phai Docs",
        Opener::Calc => "ตารางไผ่ · Phai Sheet",
        Opener::Impress => "แสดงไผ่ · Phai Show",
        Opener::Web => "เบราว์เซอร์ไผ่ · Phai Browser",
        Opener::Music => "เพลงไผ่ · Phai Music",
        Opener::Media => "วิดีโอไผ่ · Phai Video",
        Opener::Windows => "แอป Windows · Wine",
        Opener::Font => "ฟอนต์ · Fonts",
        Opener::Folder | Opener::None => "",
    }
}

/// The first of `openers(o)` that `have` finds.
pub fn pick_opener(o: Opener, have: &dyn Fn(&str) -> bool) -> Option<(&'static str, &'static [&'static str])> {
    openers(o).iter().copied().find(|(cmd, _)| have(cmd))
}

/// Whether program `cmd` is in one of $PATH's folders (a file that can be run).
pub fn on_path(cmd: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&path).any(|d| {
        let p = d.join(cmd);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            p.is_file() || p.with_extension("exe").is_file()
        }
    })
}

/// The kind of a file named `name` (by its extension, as Explorer does), or of a folder.
pub fn kind_of(name: &str, dir: bool) -> Kind {
    let k = |words, icon, opener| Kind { words, icon, opener, picture: false };
    if dir {
        return k("โฟลเดอร์", "files", Opener::Folder);
    }
    let ext = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => Kind { picture: true, ..k("รูป PNG", "file-image", Opener::View) },
        "jpg" | "jpeg" => Kind { picture: true, ..k("รูป JPEG", "file-image", Opener::View) },
        "gif" | "bmp" | "webp" | "avif" | "heic" | "heif" | "hif" | "tif" | "tiff" | "ico" | "cur" | "dds" | "jxr" | "wdp" | "hdp" => k("รูป", "file-image", Opener::View),
        // a camera's raw: ดูรูป opens it (phai-image, Studio's docs/dng.md); no thumbnail drawn,
        // as a whole raw is seconds to make
        "dng" => k("รูปดิบจากกล้อง", "file-image", Opener::View),
        "svg" => k("รูป SVG", "file-image", Opener::Web),
        "txt" | "log" | "md" | "ini" | "conf" | "cfg" | "json" | "xml" | "toml" | "yaml" | "yml" => k("ข้อความ", "file-text", Opener::Notes),
        "rs" | "py" | "sh" | "c" | "h" | "js" | "ts" | "css" | "php" | "java" | "go" => k("โค้ด", "file-code", Opener::Notes),
        "odt" | "doc" | "docx" | "rtf" => k("เอกสาร", "file-doc", Opener::Writer),
        "ods" | "xls" | "xlsx" | "csv" => k("ตารางคำนวณ", "file-sheet", Opener::Calc),
        "odp" | "ppt" | "pptx" => k("งานนำเสนอ", "file-slides", Opener::Impress),
        "pdf" => k("เอกสาร PDF", "file-pdf", Opener::Web),
        "html" | "htm" => k("หน้าเว็บ", "file-web", Opener::Web),
        // what phai-audio decodes goes to เพลงไผ่ (an MP4 of sound: .m4a, the audiobook .m4b, the
        // ringtone .m4r; a .mp4 is a video, for the media player); the rest to mpv until phai-audio has it
        "mp3" | "aac" | "ogg" | "oga" | "opus" | "wav" | "flac" | "m4a" | "m4b" | "m4r" => k("เสียง", "file-audio", Opener::Music),
        "m3u" | "m3u8" => k("รายการเพลง", "file-audio", Opener::Music),
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "m4v" | "mpg" | "mpeg" => k("วิดีโอ", "file-video", Opener::Media),
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "7z" | "rar" => k("ไฟล์บีบอัด", "file-zip", Opener::None),
        "exe" | "msi" => k("โปรแกรม Windows", "file-exe", Opener::Windows),
        "ttf" | "otf" | "ttc" | "otc" => k("ฟอนต์", "file-font", Opener::Font),
        "iso" | "img" => k("แผ่นดิสก์", "file-disc", Opener::None),
        "phu" => k("อัปเดตของไผ่", "file-zip", Opener::None),
        "" => k("ไฟล์", "file-blank", Opener::None),
        _ => k("ไฟล์", "file-blank", Opener::None),
    }
}

/// Bytes as people read them: `0 ไบต์`, `824 ไบต์`, `24 KB`, `2.4 MB`, `1.2 GB` (1024 each step,
/// as Explorer counts).
pub fn size_words(n: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if n < 1024 {
        return format!("{n} ไบต์");
    }
    let mut v = n as f64 / 1024.0;
    let mut u = 0;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    if v < 10.0 && u > 0 {
        format!("{:.1} {}", v, UNITS[u])
    } else {
        format!("{} {}", v.round() as u64, UNITS[u])
    }
}

/// Thai months, short (ม.ค. to ธ.ค.).
const MONTHS: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];

/// Seconds since 1970 as a date in Thailand (UTC+7): (year AD, month 1-12, day, hour, minute,
/// second), by the proleptic Gregorian calendar's civil-from-days.
pub fn civil(unix: i64) -> (i64, i64, i64, i64, i64, i64) {
    let t = unix + 7 * 3600;
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d, secs / 3600, secs % 3600 / 60, secs % 60)
}

/// A date as people read it: `7 ธ.ค. 2569 06:15` (Buddhist Era); 0: nothing.
pub fn date_words(unix: i64) -> String {
    if unix == 0 {
        return String::new();
    }
    let (y, m, d, h, min, _) = civil(unix);
    format!("{d} {} {} {:02}:{:02}", MONTHS[(m - 1) as usize], y + 543, h, min)
}

/// What a list is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    #[default]
    Name,
    Date,
    Kind,
    Size,
    /// วันที่สร้าง.
    Made,
    /// เจ้าของ, by their words.
    Owner,
    /// สิทธิ์, by the Linux bits.
    Rights,
}

/// Whose a uid is, in words (a full name, else the login; the number when there is no such person),
/// from /etc/passwd read once for the program (a list of thousands asks for each row).
pub fn owner_words(uid: u32) -> String {
    static PEOPLE: std::sync::OnceLock<std::collections::HashMap<u32, String>> = std::sync::OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        fs::read_to_string("/etc/passwd")
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split(':').collect();
                let uid = f.get(2)?.parse().ok()?;
                let full = f.get(4).and_then(|g| g.split(',').next()).map(str::trim).unwrap_or("");
                Some((uid, if full.is_empty() { f[0].to_string() } else { full.to_string() }))
            })
            .collect()
    });
    people.get(&uid).cloned().unwrap_or_else(|| if cfg!(unix) { format!("หมายเลข {uid}") } else { String::new() })
}

/// A name's key for a Thai dictionary's order: a vowel written before its consonant (เ แ โ ใ ไ)
/// is read after it (เก sorts with ก), letters of either case together, digits as numbers.
fn thai_key(s: &str) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if ('\u{0E40}'..='\u{0E44}').contains(&c) && i + 1 < chars.len() && ('\u{0E01}'..='\u{0E2E}').contains(&chars[i + 1]) {
            out.push(chars[i + 1]);
            out.push(c);
            i += 2;
            continue;
        }
        out.extend(c.to_lowercase());
        i += 1;
    }
    out
}

/// Two names in the order people expect: Thai as a dictionary has it, letters of any case together,
/// and runs of digits by their value (ไฟล์ 2 before ไฟล์ 10, as Explorer does).
pub fn compare_names(a: &str, b: &str) -> Ordering {
    let (ka, kb) = (thai_key(a), thai_key(b));
    let (mut i, mut j) = (0, 0);
    while i < ka.len() && j < kb.len() {
        let (ca, cb) = (ka[i], kb[j]);
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < ka.len() && ka[i].is_ascii_digit() {
                i += 1;
            }
            while j < kb.len() && kb[j].is_ascii_digit() {
                j += 1;
            }
            // by value: fewer digits after leading zeros is smaller; then digit by digit
            let na: String = ka[si..i].iter().collect::<String>().trim_start_matches('0').to_string();
            let nb: String = kb[sj..j].iter().collect::<String>().trim_start_matches('0').to_string();
            let o = na.len().cmp(&nb.len()).then_with(|| na.cmp(&nb));
            if o != Ordering::Equal {
                return o;
            }
            continue;
        }
        if ca != cb {
            return ca.cmp(&cb);
        }
        i += 1;
        j += 1;
    }
    (ka.len() - i).cmp(&(kb.len() - j)).then_with(|| a.cmp(b))
}

/// Sorts entries as Explorer does: folders first, then by `by` (`desc`: from the largest, the
/// latest, Z to A), names breaking ties. Each name's key is made once (n log n, a hundred thousand
/// files in a moment).
pub fn sort(entries: &mut [Entry], by: SortBy, desc: bool) {
    entries.sort_by(|a, b| {
        let first = b.dir.cmp(&a.dir);
        if first != Ordering::Equal {
            return first;
        }
        let o = match by {
            SortBy::Name => compare_names(&a.name, &b.name),
            SortBy::Date => a.modified.cmp(&b.modified).then_with(|| compare_names(&a.name, &b.name)),
            SortBy::Kind => a.kind().words.cmp(b.kind().words).then_with(|| compare_names(&a.name, &b.name)),
            SortBy::Size => a.size.cmp(&b.size).then_with(|| compare_names(&a.name, &b.name)),
            SortBy::Made => a.made.cmp(&b.made).then_with(|| compare_names(&a.name, &b.name)),
            SortBy::Owner => owner_words(a.uid).cmp(&owner_words(b.uid)).then_with(|| compare_names(&a.name, &b.name)),
            SortBy::Rights => (a.mode & 0o777).cmp(&(b.mode & 0o777)).then_with(|| compare_names(&a.name, &b.name)),
        };
        if desc {
            o.reverse()
        } else {
            o
        }
    });
}

/// A new name is all right: not empty, not `.` or `..`, no `/` or NUL, at most 255 bytes (ext4's
/// most). Else what is wrong, in Thai.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.trim().is_empty() {
        return Err("ชื่อต้องมีอย่างน้อยหนึ่งตัวอักษร");
    }
    if name == "." || name == ".." {
        return Err("ใช้ . หรือ .. เป็นชื่อไม่ได้");
    }
    if name.contains('/') || name.contains('\0') {
        return Err("ชื่อมีเครื่องหมาย / ไม่ได้");
    }
    if name.len() > 255 {
        return Err("ชื่อยาวเกินไป");
    }
    Ok(())
}

/// The first of `ชื่อ.ext`, `ชื่อ (2).ext`, `ชื่อ (3).ext`... not in `dir` (`name` as given when
/// it is free).
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    if fs::symlink_metadata(dir.join(name)).is_err() {
        return dir.join(name);
    }
    let (stem, ext) = split_ext(name);
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| fs::symlink_metadata(p).is_err()).expect("a free name")
}

/// A copy beside its original in the same folder: `ชื่อ - สำเนา.ext`, then `ชื่อ - สำเนา (2).ext`.
pub fn copy_name(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = split_ext(name);
    free_name(dir, &format!("{stem} - สำเนา{ext}"))
}

/// A name's stem and its extension with the dot (`.tar.gz` stays whole; a folder or a name with no
/// dot: all stem).
pub fn split_ext(name: &str) -> (&str, &str) {
    if let Some(stem) = name.strip_suffix(".tar.gz") {
        if !stem.is_empty() {
            return (stem, &name[stem.len()..]);
        }
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// A place in the side pane: its words, its path, its icon.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub words: String,
    pub path: PathBuf,
    pub icon: &'static str,
}

/// The person's folders (xdg-user-dirs' `~/.config/user-dirs.dirs` when there is one, else Phai's
/// Thai names), those that are there: เดสก์ท็อป ดาวน์โหลด เอกสาร รูปภาพ เพลง วิดีโอ.
pub fn places(home: &Path) -> Vec<Place> {
    // the home's seven folders (phai-sys's home: Documents on the disk, เอกสาร shown; docs/people-files.md)
    phai_sys::home::folders_of(home)
        .into_iter()
        .filter(|(path, _, _)| path.is_dir())
        .map(|(path, key, thai)| Place { words: thai.to_string(), path, icon: folder_icon(key) })
        .collect()
}

/// The icon of a folder of kind `key` (user-dirs.dirs' key).
pub fn folder_icon(key: &str) -> &'static str {
    match key {
        "XDG_DESKTOP_DIR" => "folder-desk",
        "XDG_DOWNLOAD_DIR" => "folder-down",
        "XDG_DOCUMENTS_DIR" => "folder-doc",
        "XDG_PICTURES_DIR" => "folder-photo",
        "XDG_MUSIC_DIR" => "folder-music",
        "XDG_VIDEOS_DIR" => "folder-video",
        _ => "folder-plain",
    }
}

/// The words a folder is shown by: a folder of kind at the top of `home` by its Thai name (Documents
/// is เอกสาร), anything else by its own name.
pub fn shown_name(home: &Path, path: &Path) -> Option<&'static str> {
    phai_sys::home::thai_name(home, path)
}

/// A drive the person may open: its words (its folder's name), where it is, whether it may be
/// taken out (a USB stick under /media, /run/media or /mnt).
#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    pub words: String,
    pub path: PathBuf,
    pub removable: bool,
    pub dev: String,
    /// Its letter, as Windows gives one: C for the system, D, E... for the drives put in, in the order they
    /// were mounted; None past Z. Never shown (the owner, 2026-12-14: "ฉันคิดว่า ไม่ต้องมี c: ดีกว่านะ"): only
    /// a place typed as Windows writes it (`C:\Users\...`) is taken by it, for hands used to Windows.
    pub letter: Option<char>,
}

/// The drives in `/proc/mounts`' words: the system's own (`/`) and every mount under /media,
/// /run/media and /mnt (spaces in a mount point are written `\040` there).
pub fn drives(mounts: &str) -> Vec<Drive> {
    let unescape = |s: &str| {
        let mut out = String::new();
        let b = s.as_bytes();
        let mut i = 0;
        let mut bytes = Vec::new();
        while i < b.len() {
            if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
                bytes.push(u8::from_str_radix(&s[i + 1..i + 4], 8).unwrap_or(b'?'));
                i += 4;
            } else {
                bytes.push(b[i]);
                i += 1;
            }
        }
        out.push_str(&String::from_utf8_lossy(&bytes));
        out
    };
    let mut out = Vec::new();
    for line in mounts.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 3 {
            continue;
        }
        let (dev, at) = (f[0], unescape(f[1]));
        if at == "/" {
            out.insert(0, Drive { words: SYSTEM_DISK.into(), path: "/".into(), removable: false, dev: dev.into(), letter: None });
        } else if ["/media/", "/run/media/", "/mnt/"].iter().any(|p| at.starts_with(p)) && dev.starts_with("/dev/") {
            let words = Path::new(&at).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| at.clone());
            out.push(Drive { words, path: at.into(), removable: true, dev: dev.into(), letter: None });
        }
    }
    // the letters, kept inside (never in the words shown)
    let mut next = b'D';
    for d in out.iter_mut() {
        let l = if d.path == Path::new("/") {
            Some('C')
        } else if next <= b'Z' {
            next += 1;
            Some((next - 1) as char)
        } else {
            None
        };
        d.letter = l;
    }
    out
}

/// The system disk's words: all of the machine's files, its `/` (the owner, 2026-12-14, of ดิสก์ระบบ: "มันก้คือ
/// this pc ไม่ใช่รึ", then "รวมเลย"): on เครื่องนี้ a tile of this name; in the path bar no word of its own,
/// เครื่องนี้ › usr › share.
pub const SYSTEM_DISK: &str = "ไฟล์ทั้งหมด";

/// A place typed as Windows writes it (`C:\Users\somjai\Documents`, `d:/รูป`): the drive by its letter,
/// then each part (Users is /home; เอกสาร is the folder of kind under the person's home). Shown back as
/// the place really is: Linux's own names are never renamed (the owner, 2026-12-14: "มันจะเสียเอกลักษณ์
/// ทั้งคนที่ใช้ linux เดิม และ user windows"). None when it is not written as Windows writes it, or
/// the letter is no drive's.
pub fn windows_path(typed: &str, drives: &[Drive], home: &Path) -> Option<PathBuf> {
    let t = typed.trim();
    let mut ch = t.chars();
    let letter = ch.next()?.to_ascii_uppercase();
    if !letter.is_ascii_alphabetic() || ch.next() != Some(':') {
        return None;
    }
    let rest = &t[2..];
    if !(rest.is_empty() || rest.starts_with('\\') || rest.starts_with('/')) {
        return None;
    }
    let top = drives.iter().find(|d| d.letter == Some(letter))?.path.clone();
    let mut at = top.clone();
    for part in rest.split(['\\', '/']).filter(|p| !p.is_empty() && *p != ".") {
        // .. never goes above the drive's own top
        let next = if part == ".." {
            if at == top { at.clone() } else { at.parent().map(Path::to_path_buf).unwrap_or(at.clone()) }
        } else if at == Path::new("/") && part.eq_ignore_ascii_case("users") {
            PathBuf::from("/home")
        } else if at == home {
            phai_sys::home::folders_of(home).into_iter().find(|(_, _, thai)| *thai == part).map(|(p, _, _)| p).unwrap_or_else(|| at.join(part))
        } else {
            at.join(part)
        };
        at = next;
    }
    Some(at)
}

/// Whose a folder is and who may do what in it, for its colour and badges (docs/people-files.md, ฟ2;
/// the owner, 2026-12-14: "ทั้ง server และ desktop จะต้องแสดงให้เห็นว่า ใครทำอะไรได้", "folder + ฟันเฟือง หรือ folder +
/// user หรือ folder + user หลายๆ คน"): the system's (its owner below 1000, or nobody) grey with a gear;
/// another person's blue with a person, and a lock when this person may only look; the person's own
/// green, with people when others can reach it and read it (`others_reach`: every folder above lets
/// everyone through, as a home at 0700 does not). None where it cannot be asked (not Linux).
#[cfg(unix)]
pub fn access(path: &Path, others_reach: bool) -> Option<(phai_surface::Tone, Vec<&'static str>)> {
    use std::os::unix::fs::MetadataExt;
    use phai_surface::Tone;
    let m = fs::metadata(path).ok()?;
    let me = my_uid();
    let (owner, mode) = (m.uid(), m.mode());
    let writable = may_write(path);
    // ส่วนกลาง: everyone's
    if path == Path::new(phai_sys::share::COMMON) {
        return Some((Tone::Mine, vec!["people"]));
    }
    // opened to the people of the machine (phai_sys::share): its group entry lets them read
    let people = people_gid().and_then(|g| phai_sys::share::group_perm(path, g)).is_some_and(|p| p & 4 != 0);
    Some(if owner == me {
        (Tone::Mine, if people || (others_reach && mode & 0o004 != 0) { vec!["people"] } else { vec![] })
    } else if owner < 1000 || owner == 65534 {
        (Tone::System, vec!["gear"])
    } else if writable {
        (Tone::Others, vec!["user"])
    } else {
        (Tone::Others, vec!["user", "lock"])
    })
}

#[cfg(not(unix))]
pub fn access(_path: &Path, _others_reach: bool) -> Option<(phai_surface::Tone, Vec<&'static str>)> {
    None
}

/// Whether everyone may pass through every folder from `/` down to `dir` (its search bit for others).
#[cfg(unix)]
pub fn others_reach(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    dir.ancestors().all(|a| fs::metadata(a).is_ok_and(|m| m.mode() & 0o001 != 0))
}

#[cfg(not(unix))]
pub fn others_reach(_dir: &Path) -> bool {
    false
}

#[cfg(unix)]
fn my_uid() -> u32 {
    extern "C" {
        fn getuid() -> u32;
    }
    // SAFETY: getuid(2) takes nothing and cannot fail.
    unsafe { getuid() }
}

#[cfg(unix)]
fn may_write(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
    }
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // W_OK 2 (unistd.h)
    // SAFETY: `c` is a NUL-terminated path living through the call.
    unsafe { access(c.as_ptr(), 2) == 0 }
}

/// Whether the person may open what is at `path` (a folder: read and go in; a file: read), by
/// access(2) with their own rights. What they may not open is not shown at all (the owner,
/// 2026-12-14: "หรือไม่มีสิทธ์เลย ก็มองไม่เห็น folder นั้นๆ").
#[cfg(unix)]
pub fn may_open(path: &Path, dir: bool) -> bool {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
    }
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // R_OK 4, X_OK 1 (unistd.h)
    // SAFETY: `c` is a NUL-terminated path living through the call.
    unsafe { access(c.as_ptr(), if dir { 4 | 1 } else { 4 }) == 0 }
}

#[cfg(not(unix))]
pub fn may_open(_path: &Path, _dir: bool) -> bool {
    true
}

/// The space of the file system holding `dir`: (bytes in all, bytes free for the person), by
/// statvfs(3); None where it cannot be asked.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub fn space(dir: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn statvfs(path: *const std::ffi::c_char, buf: *mut [u64; 16]) -> i32;
    }
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // struct statvfs on 64-bit Linux: f_bsize, f_frsize, f_blocks, f_bfree, f_bavail, ... 8 bytes
    // each (112 in all); the buffer of 128 is never too small (as phai-backup's free_bytes)
    let mut buf = [0u64; 16];
    // SAFETY: `c` is a NUL-terminated path living through the call; `buf` is larger than the
    // struct the C library writes.
    let r = unsafe { statvfs(c.as_ptr(), &mut buf) };
    (r == 0).then(|| (buf[1].saturating_mul(buf[2]), buf[1].saturating_mul(buf[4])))
}

#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
pub fn space(_dir: &Path) -> Option<(u64, u64)> {
    None
}

/// Where phaid mounts an office person's shares (docs/link.md: /run/phai-office/LOGIN/SHARE).
pub const OFFICE_TOP: &str = "/run/phai-office";

/// The office's shares mounted for `login`, from /proc/mounts' words and `LOGIN.shares`'
/// (`name<TAB>shown name` a line, written by phaid as the person's): none unless that mount is
/// there. Read from files only, never from the share itself, so a Server away holds nothing up.
pub fn office_shares(mounts: &str, login: &str, shares: &str) -> Vec<Place> {
    let at = format!("{OFFICE_TOP}/{login}");
    let mounted = mounts.lines().any(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        f.len() >= 3 && f[1] == at && f[2] == "fuse.phai"
    });
    if login.is_empty() || login.contains('/') || !mounted {
        return vec![];
    }
    shares
        .lines()
        .filter_map(|l| {
            let (n, d) = l.split_once('\t')?;
            let ok = !n.is_empty() && n != "." && n != ".." && !n.contains('/');
            ok.then(|| Place { words: if d.trim().is_empty() { n } else { d.trim() }.to_string(), path: PathBuf::from(format!("{at}/{n}")), icon: "folder-plain" })
        })
        .take(256)
        .collect()
}

/// This program's person's login, from /etc/passwd by the uid it runs as.
pub fn login_name() -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(uid) = fs::metadata("/proc/self").map(|m| m.uid()) else { return String::new() };
        let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
        passwd.lines().find(|l| l.split(':').nth(2) == Some(uid.to_string().as_str())).and_then(|l| l.split(':').next()).unwrap_or("").to_string()
    }
    #[cfg(not(unix))]
    String::new()
}

/// The Server's shared folders, a path a line (written as root, after the owner's password, by
/// `phai-files --share`; the file sharing service serves them).
pub const SHARES_FILE: &str = "/etc/phai/shares";

/// Whether this machine is Phai Server (`VARIANT_ID=server` in /etc/phai-release).
pub fn is_server() -> bool {
    std::fs::read_to_string("/etc/phai-release").is_ok_and(|r| r.lines().any(|l| l.trim() == "VARIANT_ID=server"))
}

/// Whether this program runs as root (the machine's keeper).
pub fn is_root() -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
    }
    #[cfg(not(unix))]
    false
}

/// The shared folders in a shares file's words (blank lines and `#` lines left out, each once).
pub fn parse_shares(text: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let p = PathBuf::from(l);
        if l.starts_with('/') && !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// A shares file's words with `dir` shared (`on`) or not, the others kept in their order.
pub fn shares_with(text: &str, dir: &Path, on: bool) -> String {
    let mut v = parse_shares(text);
    v.retain(|p| p != dir);
    if on {
        v.push(dir.to_path_buf());
    }
    let mut out = String::from("# Phai Server's shared folders, a path a line (ไฟล์: แชร์โฟลเดอร์นี้)\n");
    for p in v {
        out.push_str(&p.to_string_lossy());
        out.push('\n');
    }
    out
}

/// The Server's shared folders now.
pub fn shares() -> Vec<PathBuf> {
    parse_shares(&fs::read_to_string(SHARES_FILE).unwrap_or_default())
}

/// The person's trash (Trash specification 1.0): `$XDG_DATA_HOME/Trash`, else
/// `~/.local/share/Trash`.
pub fn home_trash(home: &Path) -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".local/share")).join("Trash")
}

/// A path written for a `.trashinfo`'s `Path=` (RFC 2396's escaping: every byte but unreserved
/// ones and `/` as %XX).
pub fn url_escape(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A `.trashinfo`'s `Path=` read back.
pub fn url_unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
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

/// A `.trashinfo` file's words for `original` thrown away at `unix` (local time, Thailand's).
pub fn trash_info(original: &Path, unix: i64) -> String {
    let (y, m, d, h, min, s) = civil(unix);
    format!("[Trash Info]\nPath={}\nDeletionDate={y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}\n", url_escape(&original.to_string_lossy()))
}

/// What a `.trashinfo` says: the original path (absolute, or relative to the trash's drive) and
/// when it was thrown away (as written).
pub fn read_trash_info(text: &str) -> Option<(String, String)> {
    if !text.lines().any(|l| l.trim() == "[Trash Info]") {
        return None;
    }
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string()));
    Some((url_unescape(&get("Path=")?), get("DeletionDate=").unwrap_or_default()))
}

/// Something in the trash: its place there, where it came from, when it was thrown away.
#[derive(Debug, Clone, PartialEq)]
pub struct Trashed {
    pub entry: Entry,
    pub from: PathBuf,
    pub when: String,
    pub info: PathBuf,
}

/// Everything in the trash `trash` (its `files` with their `info`).
pub fn trash_list(trash: &Path) -> Vec<Trashed> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(trash.join("files")) else { return out };
    for d in rd.flatten() {
        let Ok(e) = entry(&d.path()) else { continue };
        let info = trash.join("info").join(format!("{}.trashinfo", d.file_name().to_string_lossy()));
        let (from, when) = fs::read_to_string(&info).ok().and_then(|t| read_trash_info(&t)).unwrap_or_default();
        out.push(Trashed { entry: e, from: PathBuf::from(from), when, info });
    }
    out
}

/// The work that takes a while, done on its own thread.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// Copies into the folder `to`.
    Copy { from: Vec<PathBuf>, to: PathBuf },
    /// Moves into the folder `to`.
    Move { from: Vec<PathBuf>, to: PathBuf },
    /// Into the trash `trash` (the person's own).
    Trash { from: Vec<PathBuf>, trash: PathBuf },
    /// Gone for good.
    Delete { from: Vec<PathBuf> },
    /// Back from the trash to where each came from.
    Restore { items: Vec<(PathBuf, PathBuf, PathBuf)> },
    /// Each moved back where it was (an undone move): (where it is, where it was).
    Back { pairs: Vec<(PathBuf, PathBuf)> },
    /// A folder of the person's home opened to the people of the machine, or closed to them
    /// (docs/people-files.md 5, phai_sys::share).
    People { dir: PathBuf, level: phai_sys::share::Level },
}

/// What to do with a name already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Clash {
    /// Ask first (the window does, before the job starts): the job itself keeps both.
    #[default]
    KeepBoth,
    Replace,
    Skip,
}

/// What the work is doing now (told as it goes, the owner's rule: whatever loads shows what it is
/// doing).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Progress {
    /// Its words: กำลังคัดลอก รูป.png (3 จาก 120).
    pub doing: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub done: usize,
    pub total: usize,
    /// Finished (with or without trouble).
    pub finished: bool,
    /// What went wrong, each by name.
    pub errors: Vec<String>,
    /// What it made (to be chosen in the window after a paste).
    pub made: Vec<PathBuf>,
    /// Each thing it moved or copied: (from, to), and for the trash its .trashinfo (to undo it).
    pub pairs: Vec<(PathBuf, PathBuf, Option<PathBuf>)>,
}

/// The names in `from` that are already in `to` (a paste that would clash).
pub fn clashes(from: &[PathBuf], to: &Path) -> Vec<String> {
    from.iter().filter(|p| p.parent() != Some(to)).filter_map(|p| p.file_name()).filter(|n| fs::symlink_metadata(to.join(n)).is_ok()).map(|n| n.to_string_lossy().into_owned()).collect()
}

/// Whether `inner` is `outer` or inside it (a folder copied into itself).
pub fn inside(inner: &Path, outer: &Path) -> bool {
    let (a, b) = (fs::canonicalize(inner).unwrap_or_else(|_| inner.to_path_buf()), fs::canonicalize(outer).unwrap_or_else(|_| outer.to_path_buf()));
    a.starts_with(&b)
}

/// The bytes and files a copy of `paths` would write (links not followed).
pub fn measure(paths: &[PathBuf], stop: &AtomicBool) -> (u64, usize) {
    let mut bytes = 0u64;
    let mut n = 0usize;
    let mut stack: Vec<PathBuf> = paths.to_vec();
    while let Some(p) = stack.pop() {
        if stop.load(AtomicOrdering::Relaxed) {
            break;
        }
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        n += 1;
        if m.is_dir() {
            if let Ok(rd) = fs::read_dir(&p) {
                stack.extend(rd.flatten().map(|d| d.path()));
            }
        } else if m.is_file() {
            bytes += m.len();
        }
    }
    (bytes, n)
}

/// Does `job` on this thread, telling `tx` as it goes; `stop` set: it stops after the file it is
/// on (that file's half removed). `clash`: what to do with a name already there.
pub fn run(job: Job, clash: Clash, tx: &Sender<Progress>, stop: &AtomicBool) -> Progress {
    let mut p = Progress::default();
    let send = |p: &Progress| {
        let _ = tx.send(p.clone());
    };
    match job {
        Job::Copy { from, to } => {
            copy_or_move(&from, &to, false, clash, &mut p, &send, stop);
            settle_people(&to, &mut p);
        }
        Job::Move { from, to } => {
            copy_or_move(&from, &to, true, clash, &mut p, &send, stop);
            settle_people(&to, &mut p);
        }
        Job::People { dir, level } => people(&dir, level, &mut p, &send, stop),
        Job::Trash { from, trash } => {
            p.total = from.len();
            for f in &from {
                if stop.load(AtomicOrdering::Relaxed) {
                    break;
                }
                p.doing = format!("กำลังย้ายไปถังขยะ {} ({} จาก {})", name_of(f), p.done + 1, p.total);
                send(&p);
                match to_trash(f, &trash) {
                    Ok(at) => {
                        let info = trash.join("info").join(format!("{}.trashinfo", name_of(&at)));
                        p.pairs.push((f.clone(), at, Some(info)));
                    }
                    Err(e) => p.errors.push(format!("{}: {}", name_of(f), thai_error(&e))),
                }
                p.done += 1;
            }
        }
        Job::Delete { from } => {
            p.total = from.len();
            for f in &from {
                if stop.load(AtomicOrdering::Relaxed) {
                    break;
                }
                p.doing = format!("กำลังลบ {} ({} จาก {})", name_of(f), p.done + 1, p.total);
                send(&p);
                let r = match fs::symlink_metadata(f) {
                    Ok(m) if m.is_dir() => fs::remove_dir_all(f),
                    Ok(_) => fs::remove_file(f),
                    Err(e) => Err(e),
                };
                if let Err(e) = r {
                    p.errors.push(format!("{}: {}", name_of(f), thai_error(&e)));
                }
                p.done += 1;
            }
        }
        Job::Back { pairs } => {
            p.total = pairs.len();
            for (now, was) in &pairs {
                p.doing = format!("กำลังย้ายกลับ {} ({} จาก {})", name_of(was), p.done + 1, p.total);
                send(&p);
                if fs::symlink_metadata(was).is_ok() {
                    p.errors.push(format!("{}: มีชื่อนี้อยู่ที่เดิมแล้ว", name_of(was)));
                } else {
                    if let Some(dir) = was.parent() {
                        let _ = fs::create_dir_all(dir);
                    }
                    match move_one(now, was) {
                        Ok(()) => p.made.push(was.clone()),
                        Err(e) => p.errors.push(format!("{}: {}", name_of(was), thai_error(&e))),
                    }
                }
                p.done += 1;
            }
        }
        Job::Restore { items } => {
            p.total = items.len();
            for (at, back, info) in &items {
                p.doing = format!("กำลังกู้คืน {} ({} จาก {})", name_of(back), p.done + 1, p.total);
                send(&p);
                let dest = match back.parent() {
                    Some(dir) => {
                        let _ = fs::create_dir_all(dir);
                        free_name(dir, &name_of(back))
                    }
                    None => back.clone(),
                };
                match move_one(at, &dest) {
                    Ok(()) => {
                        let _ = fs::remove_file(info);
                        p.made.push(dest);
                    }
                    Err(e) => p.errors.push(format!("{}: {}", name_of(back), thai_error(&e))),
                }
                p.done += 1;
            }
        }
    }
    p.finished = true;
    p.doing = if p.errors.is_empty() { "เสร็จแล้ว".into() } else { format!("เสร็จแล้ว มีปัญหา {} รายการ", p.errors.len()) };
    send(&p);
    p
}

/// The home of the person this program runs as.
pub fn my_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute() && h != Path::new("/"))
}

/// The id of the people of the machine's group (phai_sys::share::GROUP), when the machine has it.
/// Read once: phai-display makes the group at login, before any program of the session starts, and
/// it is asked for every folder drawn.
pub fn people_gid() -> Option<u32> {
    static GID: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *GID.get_or_init(|| phai_sys::share::gid_of(&fs::read_to_string("/etc/group").unwrap_or_default()))
}

/// Whether `dir` is one the person may open to the people: a folder of their own home, not the
/// home itself, not the trash, not a link.
pub fn may_open_to_people(dir: &Path) -> bool {
    let Some(home) = my_home() else { return false };
    dir != home
        && dir.starts_with(&home)
        && !dir.starts_with(home_trash(&home))
        && !dir.strip_prefix(&home).is_ok_and(|r| r.starts_with(".local/share/Trash"))
        && fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
        && people_gid().is_some()
}

/// What the people of the machine may do in `dir` by the person's list (None: it is not theirs to say).
pub fn people_level(dir: &Path) -> Option<phai_sys::share::Level> {
    let home = my_home()?;
    let rel = dir.strip_prefix(&home).ok()?;
    Some(phai_sys::share::level_at(&phai_sys::share::read_list_text(&home), rel).unwrap_or(phai_sys::share::Level::Hide))
}

/// Another person of the machine and the folders they opened to the people that this person may
/// open (docs/people-files.md 5, "คนในเครื่อง").
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub login: String,
    pub full_name: String,
    pub home: PathBuf,
    pub folders: Vec<(PathBuf, phai_sys::share::Level)>,
}

/// The other people of the machine who opened something this person may open, in /etc/passwd's
/// order: each list read from their home (it opens only when they opened something), each folder
/// shown only when it is theirs, a folder, not a link, and the kernel lets this person in
/// (access(2)): the list's word alone shows nothing.
pub fn people_of_machine() -> Vec<Person> {
    let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let group = fs::read_to_string("/etc/group").unwrap_or_default();
    let me = my_home();
    phai_display::account::people(&passwd, &group)
        .into_iter()
        .filter(|a| Some(Path::new(&a.home)) != me.as_deref())
        .filter_map(|a| {
            let home = PathBuf::from(&a.home);
            let list = phai_sys::share::read_list_text(&home);
            let folders: Vec<(PathBuf, phai_sys::share::Level)> = phai_sys::share::opened(&list).into_iter().map(|(rel, l)| (home.join(rel), l)).filter(|(p, _)| owned_folder(p, a.uid) && may_open(p, true)).collect();
            (!folders.is_empty()).then(|| Person { login: a.name.clone(), full_name: a.full_name.clone(), home, folders })
        })
        .collect()
}

/// Whether `p` is a folder (not a link) of `uid`'s.
fn owned_folder(p: &Path, uid: u32) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.uid() == uid)
    }
    #[cfg(not(unix))]
    {
        let _ = uid;
        p.is_dir()
    }
}

/// [`Job::People`]: the folder and all in it, and the way down to it, told as it goes.
fn people(dir: &Path, level: phai_sys::share::Level, p: &mut Progress, send: &dyn Fn(&Progress), stop: &AtomicBool) {
    use phai_sys::share::Level;
    let name = name_of(dir);
    let verb = match level {
        Level::Hide => "กำลังปิดไม่ให้คนในเครื่องเห็น",
        Level::View => "กำลังเปิดให้คนในเครื่องดู",
        Level::Edit => "กำลังเปิดให้คนในเครื่องดูและแก้",
    };
    let (Some(home), Some(gid)) = (my_home(), people_gid()) else {
        p.errors.push(format!("{name}: เครื่องนี้ยังไม่มีกลุ่มคนในเครื่อง (ออกจากระบบแล้วเข้าใหม่)"));
        return;
    };
    p.doing = format!("{verb} {name}…");
    send(p);
    #[cfg(unix)]
    {
        let mut step = |n: u64| {
            if n % 200 == 0 {
                send(&Progress { doing: format!("{verb} {name} ({n} รายการ)"), ..Progress::default() });
            }
        };
        match phai_sys::share::apply(&home, gid, dir, level, stop, &mut step) {
            Ok(done) => {
                p.done = done.items as usize;
                for (path, why) in done.failed.iter().take(50) {
                    let why = if why.contains("os error 95") { "ดิสก์นี้ไม่รองรับการให้สิทธิ์".to_string() } else if why.contains("os error 1)") || why.contains("os error 13") { "ไม่ใช่ของคุณ".to_string() } else { phai_sys::words::said(why) };
                    p.errors.push(format!("{}: {why}", name_of(path)));
                }
                if done.failed.len() > 50 {
                    p.errors.push(format!("และอีก {} รายการ", done.failed.len() - 50));
                }
            }
            Err(e) => p.errors.push(format!("{name}: {}", thai_error(&e))),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (home, gid, stop, level);
        p.errors.push(format!("{name}: ทำได้บน Phai OS เท่านั้น"));
    }
}

/// After a copy or a move into `to`: what came in takes the people's word of the folder (opened
/// with it, or closed), so nothing moved from elsewhere is left open or shut by mistake.
fn settle_people(to: &Path, p: &mut Progress) {
    #[cfg(unix)]
    if let (Some(home), Some(gid)) = (my_home(), people_gid()) {
        if to.starts_with(&home) {
            let stop = AtomicBool::new(false);
            if let Ok(done) = phai_sys::share::settle(&home, gid, to, &stop) {
                for (path, why) in done.failed.iter().take(10) {
                    p.errors.push(format!("{}: ให้สิทธิ์คนในเครื่องไม่ได้ ({why})", name_of(path)));
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (to, p);
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

/// An error in words people read.
pub fn thai_error(e: &io::Error) -> String {
    phai_sys::words::io(e)
}

/// A rename, else (another drive) a copy then the original removed.
fn move_one(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(18) || e.kind() == io::ErrorKind::CrossesDevices => {
            let stop = AtomicBool::new(false);
            copy_tree(from, to, &mut |_| {}, &stop)?;
            remove_any(from)
        }
        Err(e) => Err(e),
    }
}

fn remove_any(p: &Path) -> io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}

/// Moves `path` into `trash` (Trash specification: the `.trashinfo` written first with
/// O_EXCL, reserving the name, then the file moved into `files`; another drive: copied there,
/// then removed).
pub fn to_trash(path: &Path, trash: &Path) -> io::Result<PathBuf> {
    let (files, info) = (trash.join("files"), trash.join("info"));
    fs::create_dir_all(&files)?;
    fs::create_dir_all(&info)?;
    let name = name_of(path);
    let abs = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir()?.join(path) };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    for n in 1.. {
        let candidate = if n == 1 { name.clone() } else { let (s, e) = split_ext(&name); format!("{s}.{n}{e}") };
        let info_path = info.join(format!("{candidate}.trashinfo"));
        match fs::OpenOptions::new().write(true).create_new(true).open(&info_path) {
            Ok(mut f) => {
                f.write_all(trash_info(&abs, now).as_bytes())?;
                let dest = files.join(&candidate);
                if let Err(e) = move_one(path, &dest) {
                    let _ = fs::remove_file(&info_path);
                    return Err(e);
                }
                return Ok(dest);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// Copies or moves `from` into folder `to`, telling `p` as it goes.
fn copy_or_move(from: &[PathBuf], to: &Path, moving: bool, clash: Clash, p: &mut Progress, send: &dyn Fn(&Progress), stop: &AtomicBool) {
    p.doing = "กำลังนับไฟล์…".into();
    send(p);
    let (bytes, n) = measure(from, stop);
    p.total_bytes = bytes;
    p.total = n;
    for f in from {
        if stop.load(AtomicOrdering::Relaxed) {
            p.errors.push("หยุดแล้ว".into());
            break;
        }
        let name = name_of(f);
        if fs::symlink_metadata(f).is_ok_and(|m| m.is_dir()) && inside(to, f) {
            p.errors.push(format!("{name}: วางโฟลเดอร์ลงในตัวเองไม่ได้"));
            continue;
        }
        // the same folder: a copy beside it (a move there does nothing)
        let same = f.parent() == Some(to);
        if same && moving {
            continue;
        }
        let mut dest = to.join(&name);
        if same {
            dest = copy_name(to, &name);
        } else if fs::symlink_metadata(&dest).is_ok() {
            match clash {
                Clash::Skip => {
                    p.done += 1;
                    continue;
                }
                Clash::KeepBoth => dest = free_name(to, &name),
                Clash::Replace => {
                    if let Err(e) = remove_any(&dest) {
                        p.errors.push(format!("{name}: {}", thai_error(&e)));
                        continue;
                    }
                }
            }
        }
        let r = if moving {
            match fs::rename(f, &dest) {
                Ok(()) => {
                    p.done += 1;
                    Ok(())
                }
                Err(e) if e.raw_os_error() == Some(18) || e.kind() == io::ErrorKind::CrossesDevices => {
                    copy_tree(f, &dest, &mut |step| tell(p, step, send), stop).and_then(|()| remove_any(f))
                }
                Err(e) => Err(e),
            }
        } else {
            copy_tree(f, &dest, &mut |step| tell(p, step, send), stop)
        };
        match r {
            Ok(()) => {
                p.pairs.push((f.clone(), dest.clone(), None));
                p.made.push(dest);
            }
            Err(e) => p.errors.push(format!("{name}: {}", thai_error(&e))),
        }
    }
}

/// A step of a copy: a file begun (its name) or bytes written.
enum Step<'a> {
    File(&'a str),
    Bytes(u64),
}

fn tell(p: &mut Progress, step: Step, send: &dyn Fn(&Progress)) {
    match step {
        Step::File(name) => {
            p.done += 1;
            p.doing = format!("กำลังคัดลอก {name} ({} จาก {})", p.done.min(p.total.max(1)), p.total.max(1));
            send(p);
        }
        Step::Bytes(n) => {
            let before = p.done_bytes;
            p.done_bytes += n;
            // told each 4 MiB, not each chunk
            if before >> 22 != p.done_bytes >> 22 {
                send(p);
            }
        }
    }
}

/// Copies `from` (a file, a link or a folder with all in it) to `to`, which is not there yet.
/// A file is written whole or not at all: stopped or failed, its half is removed.
fn copy_tree(from: &Path, to: &Path, on: &mut dyn FnMut(Step), stop: &AtomicBool) -> io::Result<()> {
    let m = fs::symlink_metadata(from)?;
    let name = name_of(from);
    on(Step::File(&name));
    if m.file_type().is_symlink() {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
        #[cfg(not(unix))]
        return fs::copy(from, to).map(|_| ());
    }
    if m.is_dir() {
        fs::create_dir(to)?;
        let mut kids: Vec<PathBuf> = fs::read_dir(from)?.flatten().map(|d| d.path()).collect();
        kids.sort();
        for k in kids {
            if stop.load(AtomicOrdering::Relaxed) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
            }
            copy_tree(&k, &to.join(k.file_name().unwrap_or_default()), on, stop)?;
        }
        let _ = fs::set_permissions(to, m.permissions());
        return Ok(());
    }
    let r = (|| -> io::Result<()> {
        let mut src = fs::File::open(from)?;
        let mut dst = fs::OpenOptions::new().write(true).create_new(true).open(to)?;
        let mut buf = vec![0u8; 1 << 20];
        loop {
            if stop.load(AtomicOrdering::Relaxed) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
            }
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n])?;
            on(Step::Bytes(n as u64));
        }
        dst.sync_all()?;
        let _ = fs::set_permissions(to, m.permissions());
        Ok(())
    })();
    if r.is_err() {
        let _ = fs::remove_file(to);
    }
    r
}

/// Starts `job` on its own thread: what it does comes on the channel; set the flag to stop it.
pub fn start(job: Job, clash: Clash) -> (std::sync::mpsc::Receiver<Progress>, Arc<AtomicBool>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    std::thread::spawn(move || {
        run(job, clash, &tx, &s);
    });
    (rx, stop)
}

/// Files whose names hold `words` (any case) under `dir`, folder by folder, at most `most`;
/// links never followed (a loop cannot trap it), hidden folders left out unless asked.
pub fn search(dir: &Path, words: &str, most: usize, hidden: bool, stop: &AtomicBool) -> Vec<Entry> {
    let w = words.to_lowercase();
    let mut out = Vec::new();
    let mut queue = std::collections::VecDeque::from([dir.to_path_buf()]);
    while let Some(d) = queue.pop_front() {
        if stop.load(AtomicOrdering::Relaxed) || out.len() >= most {
            break;
        }
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for x in rd.flatten() {
            let name = x.file_name().to_string_lossy().into_owned();
            if !hidden && name.starts_with('.') {
                continue;
            }
            let Ok(ft) = x.file_type() else { continue };
            if name.to_lowercase().contains(&w) {
                if let Ok(e) = entry(&x.path()) {
                    out.push(e);
                    if out.len() >= most {
                        break;
                    }
                }
            }
            if ft.is_dir() {
                queue.push_back(x.path());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("phai-files-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// The Server's shares: read, one added, one taken away, each once.
    #[test]
    fn the_server_s_shares() {
        let text = "# x\n/srv/งาน\n\nrelative\n/srv/บัญชี\n/srv/งาน\n";
        assert_eq!(parse_shares(text), vec![PathBuf::from("/srv/งาน"), PathBuf::from("/srv/บัญชี")]);
        let more = shares_with(text, Path::new("/srv/ห้องประชุม"), true);
        assert_eq!(parse_shares(&more).len(), 3);
        let less = shares_with(&more, Path::new("/srv/งาน"), false);
        assert_eq!(parse_shares(&less), vec![PathBuf::from("/srv/บัญชี"), PathBuf::from("/srv/ห้องประชุม")]);
        assert_eq!(parse_shares(&shares_with(&less, Path::new("/srv/บัญชี"), true)).len(), 2, "shared twice: once");
    }

    #[test]
    fn sizes_and_dates_as_people_read_them() {
        assert_eq!(size_words(0), "0 ไบต์");
        assert_eq!(size_words(824), "824 ไบต์");
        assert_eq!(size_words(24 * 1024), "24 KB");
        assert_eq!(size_words(2_516_582), "2.4 MB");
        assert_eq!(size_words(5 * 1024 * 1024 * 1024 + 1), "5.0 GB", "more than 4 GB: u64");
        // 2026-12-06 23:15 UTC is 7 ธ.ค. 2569 06:15 in Thailand
        assert_eq!(date_words(1_796_598_900), "7 ธ.ค. 2569 06:15");
        assert_eq!(date_words(0), "");
        assert_eq!(civil(951_782_400).1, 2, "29 Feb 2000 (a leap day)");
    }

    #[test]
    fn kinds_by_extension() {
        assert_eq!(kind_of("หน้าเข้าระบบ.PNG", false).words, "รูป PNG");
        assert!(kind_of("a.jpg", false).picture);
        // every kind phai-image reads opens in ดูรูป
        for name in ["a.JXR", "b.dds", "c.cur", "d.dng", "e.AVIF"] {
            assert_eq!(kind_of(name, false).opener, Opener::View, "{name}");
        }
        assert_eq!(kind_of("IMG_0001.DNG", false).words, "รูปดิบจากกล้อง");
        assert_eq!(kind_of("IMG_0002.HEIC", false).opener, Opener::View);
        assert_eq!(kind_of("งบ 2570.xlsx", false).opener, Opener::Calc);
        assert_eq!(kind_of("setup.exe", false).opener, Opener::Windows);
        // Phai's own program first, a temporary one when it is missing, none: its name told
        let have = |list: &'static [&'static str]| move |c: &str| list.contains(&c);
        assert_eq!(pick_opener(Opener::Writer, &have(&["libreoffice", "phai-docs"])).map(|o| o.0), Some("phai-docs"));
        // A machine that still has Phai Office 0.1 under its old program names opens them too.
        assert_eq!(pick_opener(Opener::Writer, &have(&["libreoffice", "phai-bai"])).map(|o| o.0), Some("phai-bai"));
        assert_eq!(pick_opener(Opener::Writer, &have(&["phai-bai", "phai-docs"])).map(|o| o.0), Some("phai-docs"));
        assert_eq!(pick_opener(Opener::Writer, &have(&["libreoffice"])), Some(("libreoffice", &["--writer"][..])));
        assert_eq!(pick_opener(Opener::Web, &have(&[])), None);
        assert_eq!(pick_opener(Opener::Web, &have(&["firefox-esr"])).map(|o| o.0), Some("firefox-esr"), "Alpine's name of it");
        assert_eq!(pick_opener(Opener::Web, &have(&["firefox-esr", "phai-browser"])).map(|o| o.0), Some("phai-browser"));
        assert_eq!(opener_name(Opener::Web), "เบราว์เซอร์ไผ่ · Phai Browser");
        assert_eq!(pick_opener(kind_of("ใบเสนอราคา.pdf", false).opener, &have(&["phai-browser"])).map(|o| o.0), Some("phai-browser"));
        assert!(pick_opener(Opener::None, &|_| true).is_none() && pick_opener(Opener::Folder, &|_| true).is_none());
        assert_eq!(kind_of("Kanit-Bold.TTF", false).opener, Opener::Font, "a font opens in ฟอนต์, its extension in any case");
        assert_eq!(kind_of("NotoSansCJK.ttc", false).words, "ฟอนต์");
        assert_eq!(kind_of(".bashrc", false).words, "ไฟล์", "a dot file has no extension");
        assert_eq!(kind_of("งาน", true).opener, Opener::Folder);
        // sound in MP4 to เพลงไผ่, a video in MP4 to the media player
        for name in ["เพลง.m4a", "หนังสือเสียง.M4B", "เสียงเรียก.m4r", "a.opus", "b.aac"] {
            assert_eq!(kind_of(name, false).opener, Opener::Music, "{name}");
        }
        assert_eq!(kind_of("หนัง.mp4", false).opener, Opener::Media);
    }

    /// Names as a Thai dictionary and Explorer sort them: เ before its consonant reads after it,
    /// numbers by their value, case together, folders first.
    #[test]
    fn names_sort_as_people_expect() {
        let mut names = vec!["ไฟล์ 10", "ไฟล์ 2", "ก", "เก", "ข", "Banana", "apple", "ไฟล์ 02a", "ค"];
        names.sort_by(|a, b| compare_names(a, b));
        assert_eq!(names, vec!["apple", "Banana", "ก", "เก", "ข", "ค", "ไฟล์ 2", "ไฟล์ 02a", "ไฟล์ 10"]);
        let e = |n: &str, dir: bool, size: u64| Entry { name: n.into(), path: n.into(), dir, size, ..Entry::default() };
        let mut v = vec![e("b.txt", false, 5), e("โฟลเดอร์", true, 0), e("a.txt", false, 50)];
        sort(&mut v, SortBy::Size, true);
        assert_eq!(v.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["โฟลเดอร์", "a.txt", "b.txt"], "folders first, then the largest");
    }

    /// A hundred thousand names sorted in a moment (n log n).
    #[test]
    fn a_hundred_thousand_names_sort_quickly() {
        let mut v: Vec<Entry> = (0..100_000).rev().map(|i| Entry { name: format!("ไฟล์ {i}.txt"), size: i, ..Entry::default() }).collect();
        let t = std::time::Instant::now();
        sort(&mut v, SortBy::Name, false);
        assert_eq!(v[0].name, "ไฟล์ 0.txt");
        assert_eq!(v[99_999].name, "ไฟล์ 99999.txt");
        assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
    }

    #[test]
    fn names_free_and_checked() {
        let d = tmp("names");
        fs::write(d.join("รูป.png"), b"x").unwrap();
        fs::write(d.join("รูป (2).png"), b"x").unwrap();
        assert_eq!(free_name(&d, "รูป.png"), d.join("รูป (3).png"));
        assert_eq!(free_name(&d, "ใหม่.png"), d.join("ใหม่.png"));
        assert_eq!(copy_name(&d, "รูป.png"), d.join("รูป - สำเนา.png"));
        assert_eq!(split_ext("งาน.tar.gz"), ("งาน", ".tar.gz"));
        assert_eq!(split_ext(".bashrc"), (".bashrc", ""));
        assert!(check_name("a/b").is_err());
        assert!(check_name("..").is_err());
        assert!(check_name(&"ก".repeat(90)).is_err(), "270 bytes: too long for ext4");
        assert!(check_name("งานประชุม 7 ธ.ค.").is_ok());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn office_shares_from_files() {
        let mounts = "phai-office /run/phai-office/somchai fuse.phai rw,nosuid,nodev 0 0\n/dev/sda1 / ext4 rw 0 0\n";
        let shares = "docs\tเอกสาร\nbare\t\n../x\tไม่\na/b\tไม่\n\nno-tab\n";
        let p = office_shares(mounts, "somchai", shares);
        let got: Vec<(&str, &str)> = p.iter().map(|p| (p.words.as_str(), p.path.to_str().unwrap())).collect();
        assert_eq!(got, [("เอกสาร", "/run/phai-office/somchai/docs"), ("bare", "/run/phai-office/somchai/bare")]);
        assert!(office_shares(mounts, "somying", shares).is_empty(), "not mounted for them");
        assert!(office_shares("x /run/phai-office/somchai tmpfs rw 0 0\n", "somchai", shares).is_empty(), "not Phai's mount");
        assert!(office_shares(mounts, "", shares).is_empty());
        let many: String = (0..1000).map(|i| format!("s{i}\tแชร์ {i}\n")).collect();
        assert_eq!(office_shares(mounts, "somchai", &many).len(), 256);
    }

    #[test]
    fn places_and_drives() {
        let home = tmp("home");
        fs::create_dir(home.join("เอกสาร")).unwrap();
        fs::create_dir(home.join("Downloads")).unwrap();
        fs::create_dir_all(home.join(".config")).unwrap();
        fs::write(home.join(".config/user-dirs.dirs"), "XDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\nXDG_DESKTOP_DIR=\"$HOME/\"\n").unwrap();
        let p = places(&home);
        assert_eq!(p.iter().map(|x| x.words.as_str()).collect::<Vec<_>>(), vec!["ดาวน์โหลด", "เอกสาร"], "only those there; Downloads by user-dirs");
        assert_eq!(p[0].path, home.join("Downloads"));
        fs::remove_dir_all(&home).unwrap();
        let mounts = "/dev/sda2 / ext4 rw 0 0\nproc /proc proc rw 0 0\n/dev/sdb1 /media/phai/PHAI\\040TEST vfat rw 0 0\ntmpfs /media/x tmpfs rw 0 0\n";
        let d = drives(mounts);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].words.as_str(), d[0].removable, d[0].letter), ("ไฟล์ทั้งหมด", false, Some('C')));
        assert_eq!((d[1].words.as_str(), d[1].path.clone(), d[1].removable, d[1].letter), ("PHAI TEST", PathBuf::from("/media/phai/PHAI TEST"), true, Some('D')), "a space in the mount point");
        // past Z: no letter, the name alone
        let many: String = (0..30).map(|i| format!("/dev/sd{i} /media/p/S{i} vfat rw 0 0\n")).collect();
        let d = drives(&format!("/dev/sda2 / ext4 rw 0 0\n{many}"));
        assert_eq!((d[23].letter, d[24].letter, d[24].words.as_str()), (Some('Z'), None, "S23"));
    }

    #[test]
    fn a_place_typed_as_windows_writes_it() {
        // typed as Windows writes it
        let drives = drives("/dev/sda2 / ext4 rw 0 0\n/dev/sdb1 /media/p/PHAI vfat rw 0 0\n");
        let home = Path::new("/home/somjai");
        assert_eq!(windows_path(r"C:\Users\somjai", &drives, home), Some(PathBuf::from("/home/somjai")));
        assert_eq!(windows_path(r"C:\Users\somjai\เอกสาร\งาน", &drives, home), Some(PathBuf::from("/home/somjai/Documents/งาน")), "เอกสาร is Documents on the disk");
        assert_eq!(windows_path(r"C:\usr\share", &drives, home), Some(PathBuf::from("/usr/share")));
        assert_eq!(windows_path(r"D:\รูป", &drives, home), Some(PathBuf::from("/media/p/PHAI/รูป")));
        assert_eq!(windows_path(r"C:", &drives, home), Some(PathBuf::from("/")));
        assert_eq!(windows_path(r"C:\..\..", &drives, home), Some(PathBuf::from("/")), "never above the drive's top");
        assert_eq!(windows_path(r"D:\..\..", &drives, home), Some(PathBuf::from("/media/p/PHAI")));
        assert_eq!(windows_path(r"E:\", &drives, home), None, "no drive E:");
        assert_eq!(windows_path("/home/somjai", &drives, home), None, "a Linux path is not Windows'");
        assert_eq!(windows_path("C:x", &drives, home), None);
        assert_eq!(windows_path("", &drives, home), None);
    }

    #[test]
    fn the_trash_as_its_specification_says() {
        assert_eq!(url_escape("/home/phai/รูป a.png"), "/home/phai/%E0%B8%A3%E0%B8%B9%E0%B8%9B%20a.png");
        assert_eq!(url_unescape(&url_escape("/home/phai/รูป a.png")), "/home/phai/รูป a.png");
        let info = trash_info(Path::new("/home/phai/a b.txt"), 1_796_598_900);
        assert_eq!(info, "[Trash Info]\nPath=/home/phai/a%20b.txt\nDeletionDate=2026-12-07T06:15:00\n");
        assert_eq!(read_trash_info(&info), Some(("/home/phai/a b.txt".into(), "2026-12-07T06:15:00".into())));
        let d = tmp("trash");
        let trash = d.join("Trash");
        fs::write(d.join("ก.txt"), b"1").unwrap();
        let at = to_trash(&d.join("ก.txt"), &trash).unwrap();
        assert_eq!(at, trash.join("files/ก.txt"));
        fs::write(d.join("ก.txt"), b"2").unwrap();
        let at2 = to_trash(&d.join("ก.txt"), &trash).unwrap();
        assert_eq!(at2, trash.join("files/ก.2.txt"), "the same name again: kept apart");
        let list = trash_list(&trash);
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|t| t.from.ends_with("ก.txt")));
        // restored to where it came from
        let items: Vec<_> = list.iter().map(|t| (t.entry.path.clone(), t.from.clone(), t.info.clone())).collect();
        let (tx, _rx) = std::sync::mpsc::channel();
        let p = run(Job::Restore { items }, Clash::KeepBoth, &tx, &AtomicBool::new(false));
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert!(d.join("ก.txt").exists() && d.join("ก (2).txt").exists(), "both back, the second beside the first");
        assert!(trash_list(&trash).is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    /// Copy, paste in the same folder, a clash kept both or skipped, a folder into itself
    /// refused, a move, the work telling what it does.
    #[test]
    fn copies_and_moves() {
        let d = tmp("copy");
        let src = d.join("งาน");
        fs::create_dir_all(src.join("ย่อย")).unwrap();
        fs::write(src.join("a.txt"), b"hello").unwrap();
        fs::write(src.join("ย่อย/b.bin"), vec![7u8; 3 << 20]).unwrap();
        let dest = d.join("ปลายทาง");
        fs::create_dir(&dest).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = AtomicBool::new(false);
        let p = run(Job::Copy { from: vec![src.clone()], to: dest.clone() }, Clash::KeepBoth, &tx, &stop);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert_eq!(fs::read(dest.join("งาน/ย่อย/b.bin")).unwrap().len(), 3 << 20);
        assert_eq!(p.total_bytes, 5 + (3 << 20));
        let said: Vec<Progress> = rx.try_iter().collect();
        assert!(said.iter().any(|s| s.doing.starts_with("กำลังคัดลอก")), "it says what it does");
        assert!(said.last().unwrap().finished);
        // again: the name is there; keep both, then skip
        run(Job::Copy { from: vec![src.clone()], to: dest.clone() }, Clash::KeepBoth, &tx, &stop);
        assert!(dest.join("งาน (2)/a.txt").exists());
        let p = run(Job::Copy { from: vec![src.clone()], to: dest.clone() }, Clash::Skip, &tx, &stop);
        assert!(p.made.is_empty() && !dest.join("งาน (3)").exists());
        // pasted where it is: a copy beside it
        run(Job::Copy { from: vec![src.join("a.txt")], to: src.clone() }, Clash::KeepBoth, &tx, &stop);
        assert!(src.join("a - สำเนา.txt").exists());
        // a folder into itself: refused, nothing written
        let p = run(Job::Copy { from: vec![src.clone()], to: src.join("ย่อย") }, Clash::KeepBoth, &tx, &stop);
        assert_eq!(p.errors.len(), 1);
        assert!(!src.join("ย่อย/งาน").exists());
        // a move
        run(Job::Move { from: vec![src.join("a.txt")], to: dest.clone() }, Clash::KeepBoth, &tx, &stop);
        assert!(!src.join("a.txt").exists() && dest.join("a.txt").exists());
        // stopped at once: nothing half written stays
        stop.store(true, AtomicOrdering::Relaxed);
        let p = run(Job::Copy { from: vec![src.clone()], to: d.clone() }, Clash::KeepBoth, &tx, &stop);
        assert!(!p.errors.is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_search_finds_names_and_stops_at_most() {
        let d = tmp("search");
        fs::create_dir_all(d.join("ก/ข")).unwrap();
        fs::write(d.join("ก/ข/รายงานประชุม.txt"), b"").unwrap();
        fs::write(d.join("รายงาน.odt"), b"").unwrap();
        fs::create_dir(d.join(".ซ่อน")).unwrap();
        fs::write(d.join(".ซ่อน/รายงานลับ.txt"), b"").unwrap();
        let stop = AtomicBool::new(false);
        let found = search(&d, "รายงาน", 100, false, &stop);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(search(&d, "รายงาน", 1, false, &stop).len(), 1, "at most");
        assert_eq!(search(&d, "รายงาน", 100, true, &stop).len(), 3, "hidden when asked");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_folder_read_with_its_hidden_and_links() {
        let d = tmp("read");
        fs::write(d.join("a.txt"), b"abc").unwrap();
        fs::write(d.join(".ซ่อน"), b"").unwrap();
        fs::create_dir(d.join("โฟลเดอร์")).unwrap();
        let v = read_dir(&d).unwrap();
        assert_eq!(v.len(), 3);
        let a = v.iter().find(|e| e.name == "a.txt").unwrap();
        assert_eq!((a.size, a.dir, a.hidden), (3, false, false));
        assert!(v.iter().any(|e| e.name == ".ซ่อน" && e.hidden));
        assert!(v.iter().any(|e| e.name == "โฟลเดอร์" && e.dir));
        fs::remove_dir_all(&d).unwrap();
    }
}
