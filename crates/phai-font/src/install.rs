//! Installing and taking out fonts, as a person does in Windows' Settings > Fonts (Phai Desktop's
//! ฟอนต์; the owner, 2026-12-08: "เรามี install font ได้ไหมฮึใน phai-os", "จัดเลย เขียนไว้แบบนี้แหล่ะ").
//!
//! **Checked before it is installed** ([`check`]), from the OpenType specification (1.9, "The
//! OpenType font file"): the first four bytes (0x00010000, `OTTO`, `true`, or a collection's
//! `ttcf` with versions 1 or 2 and 1 to 256 fonts, each of which is checked); each font's table
//! directory inside the file; every table record inside the file, none twice; the tables every
//! font needs (`head` with its magic number 0x5F0F3CF5, `hhea`, `maxp`, `hmtx`, `cmap` with a
//! Unicode subtable, `name`) and outlines (`glyf` with `loca`, or `CFF `, or `CFF2`); then the first
//! font read by phai-font's own reader, and its family named. A file of more than [`MAX_FILE`]
//! bytes is refused before it is read (phai-display reads no larger font either).
//!
//! **Where:** for the person alone in [`person_folder`] (`$XDG_DATA_HOME/fonts`, else
//! `~/.local/share/fonts`); for everyone on the machine in [`MACHINE`] (`/usr/local/share/fonts`,
//! written as root after the owner's password, by `phai-font-manager --for-all`). The CD's own fonts in
//! `/usr/share/fonts` are never written or taken out.
//!
//! **What-ifs:** a family already installed is not installed again ([`Refusal::Already`]); the
//! file's name is made from its family (letters, digits, Thai, `-` and `_`; at most 80 letters), a
//! name already there gets `-2`, `-3`...; the bytes checked are the bytes written (read once, so a
//! file changed between the check and the copy cannot slip through); written to a hidden `.part`
//! beside it and renamed, so a font half written is never seen and a full disk leaves nothing;
//! a link is not followed when reading what to install, nor when taking a font out; only files
//! inside the folder given are taken out ([`remove`]); a refusal says why in Thai with the file's
//! name ([`Refusal::thai`]).

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::system::FontName;

/// A font file larger than this is refused (64 MB: Windows' largest fonts are about 37 MB).
pub const MAX_FILE: u64 = 64 << 20;
/// The fonts installed for everyone on the machine (root's to write).
pub const MACHINE: &str = "/usr/local/share/fonts";
/// The fonts of a collection checked at most.
const MAX_FONTS: u32 = 256;
/// A font's tables at most (real ones have up to about 50).
const MAX_TABLES: usize = 1024;
/// A file name made from a family: its letters at most.
const MAX_NAME: usize = 80;

/// Why a font was not installed or taken out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No file there.
    NotThere,
    /// A folder, a link or a device, not a file.
    NotAFile,
    /// Larger than [`MAX_FILE`] (its size).
    TooBig(u64),
    /// Not an OpenType or TrueType font by its first bytes.
    NotAFont,
    /// A font, but broken: what is wrong (in English, for the log; the Thai is general).
    Broken(String),
    /// A family of it is installed already.
    Already(String),
    /// Not a font a person installed (the CD's own), or not in the folder given.
    NotYours,
    /// The system said no (no room, no right): its words.
    Io(String),
}

impl Refusal {
    /// What a person reads, with the file's name.
    pub fn thai(&self, file: &str) -> String {
        match self {
            Refusal::NotThere => format!("ไม่พบไฟล์ {file}"),
            Refusal::NotAFile => format!("{file} ไม่ใช่ไฟล์ฟอนต์ (เป็นโฟลเดอร์หรือลิงก์)"),
            Refusal::TooBig(n) => format!("{file} ใหญ่เกินไป ({} MB ฟอนต์ต้องไม่เกิน {} MB)", n.div_ceil(1 << 20), MAX_FILE >> 20),
            Refusal::NotAFont => format!("{file} ไม่ใช่ไฟล์ฟอนต์ OpenType หรือ TrueType"),
            Refusal::Broken(_) => format!("{file} เป็นฟอนต์ที่เสีย อ่านไม่ได้ทั้งไฟล์ จึงไม่ติดตั้ง"),
            Refusal::Already(f) => format!("มีฟอนต์ {f} ในเครื่องแล้ว"),
            Refusal::NotYours => format!("{file} เป็นฟอนต์ที่มากับระบบ เอาออกไม่ได้"),
            Refusal::Io(e) => format!("ติดตั้ง {file} ไม่ได้: {e}"),
        }
    }
}

/// What a font file is, once checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// Its families (a collection may have several), each once, in the file's order.
    pub families: Vec<String>,
    /// Whether any of its fonts draws Thai (ก has a glyph).
    pub thai: bool,
    /// How many fonts the file holds (1, or a collection's).
    pub fonts: u32,
    /// The extension its file is given: `ttf`, `otf`, `ttc` or `otc`.
    pub ext: &'static str,
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at.checked_add(2)?).map(|x| u16::from_be_bytes([x[0], x[1]]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at.checked_add(4)?).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
}

const SFNT_1: u32 = 0x0001_0000;
const OTTO: u32 = u32::from_be_bytes(*b"OTTO");
const TRUE: u32 = u32::from_be_bytes(*b"true");
const TTCF: u32 = u32::from_be_bytes(*b"ttcf");

/// The font file's bytes checked as the specification has them; what it is, or why not.
pub fn check(data: &[u8]) -> Result<Checked, Refusal> {
    if data.len() as u64 > MAX_FILE {
        return Err(Refusal::TooBig(data.len() as u64));
    }
    let broken = |s: &str| Refusal::Broken(s.to_string());
    let tag = be32(data, 0).ok_or(Refusal::NotAFont)?;
    let (dirs, cff, collection) = match tag {
        TTCF => {
            // TTCHeader: ttcTag, majorVersion, minorVersion, numFonts, tableDirectoryOffsets[numFonts]
            if !matches!(be16(data, 4), Some(1 | 2)) {
                return Err(broken("a collection of an unknown version"));
            }
            let n = be32(data, 8).ok_or_else(|| broken("a collection's header cut short"))?;
            if n == 0 || n > MAX_FONTS {
                return Err(broken("a collection of no fonts, or too many"));
            }
            let mut dirs = Vec::new();
            for i in 0..n as usize {
                dirs.push(be32(data, 12 + 4 * i).ok_or_else(|| broken("a collection's offsets cut short"))? as usize);
            }
            let cff = be32(data, dirs[0]) == Some(OTTO);
            (dirs, cff, true)
        }
        SFNT_1 | TRUE => (vec![0], false, false),
        OTTO => (vec![0], true, false),
        _ => return Err(Refusal::NotAFont),
    };
    for &d in &dirs {
        check_font(data, d).map_err(Refusal::Broken)?;
    }
    // phai-font's own reader reads the first (what is drawn), and the names are those the font menu reads
    crate::Font::parse_index(data.to_vec(), 0).map_err(|e| Refusal::Broken(format!("{e:?}")))?;
    let names = crate::system::names_in(data);
    let mut families: Vec<String> = Vec::new();
    for (f, _, _) in &names {
        if !f.trim().is_empty() && !families.iter().any(|g| g.eq_ignore_ascii_case(f)) {
            families.push(f.clone());
        }
    }
    if families.is_empty() {
        return Err(broken("no family name"));
    }
    let ext = match (collection, cff) {
        (true, true) => "otc",
        (true, false) => "ttc",
        (false, true) => "otf",
        (false, false) => "ttf",
    };
    Ok(Checked { families, thai: names.iter().any(|n| n.1), fonts: dirs.len() as u32, ext })
}

/// One font's table directory at `dir`: inside the file, its records inside the file and each once,
/// the tables every font needs there and sound enough to read. Why not, in English (for the log).
fn check_font(data: &[u8], dir: usize) -> Result<(), String> {
    let v = be32(data, dir).ok_or("a font's directory past the end")?;
    if !matches!(v, SFNT_1 | TRUE | OTTO) {
        return Err(format!("a font that begins {v:#010x}"));
    }
    let n = be16(data, dir + 4).ok_or("a table count past the end")? as usize;
    if n == 0 || n > MAX_TABLES {
        return Err(format!("{n} tables"));
    }
    let end = dir.checked_add(12 + 16 * n).ok_or("a directory past the end")?;
    if end > data.len() {
        return Err("a table directory cut short".into());
    }
    let mut seen = HashSet::new();
    let mut table = std::collections::HashMap::new();
    for i in 0..n {
        let r = dir + 12 + 16 * i;
        let tag: [u8; 4] = data[r..r + 4].try_into().map_err(|_| "a tag")?;
        let (off, len) = (be32(data, r + 8).unwrap_or(0) as usize, be32(data, r + 12).unwrap_or(0) as usize);
        if off.checked_add(len).is_none_or(|e| e > data.len()) {
            return Err(format!("table {} past the end of the file", String::from_utf8_lossy(&tag)));
        }
        if !seen.insert(tag) {
            return Err(format!("table {} twice", String::from_utf8_lossy(&tag)));
        }
        table.insert(tag, &data[off..off + len]);
    }
    let need = |t: &[u8; 4], least: usize| -> Result<&[u8], String> {
        let b = table.get(t).ok_or_else(|| format!("no {} table", String::from_utf8_lossy(t)))?;
        if b.len() < least {
            return Err(format!("{} table cut short", String::from_utf8_lossy(t)));
        }
        Ok(b)
    };
    let head = need(b"head", 54)?;
    if be32(head, 12) != Some(0x5F0F_3CF5) {
        return Err("head's magic number is wrong".into());
    }
    need(b"hhea", 36)?;
    need(b"maxp", 6)?;
    need(b"hmtx", 0)?;
    need(b"name", 6)?;
    let cmap = need(b"cmap", 4)?;
    // a Unicode subtable inside cmap (platform 0, or Windows' 3/1 and 3/10), as the reader takes
    let subs = be16(cmap, 2).unwrap_or(0) as usize;
    let unicode = (0..subs).any(|i| {
        let r = 4 + 8 * i;
        let (pid, eid, off) = (be16(cmap, r), be16(cmap, r + 2), be32(cmap, r + 4));
        matches!((pid, eid), (Some(0), _) | (Some(3), Some(1 | 10))) && off.is_some_and(|o| (o as usize) < cmap.len())
    });
    if !unicode {
        return Err("no Unicode cmap".into());
    }
    let outlines = (table.contains_key(b"glyf") && table.contains_key(b"loca")) || table.contains_key(b"CFF ") || table.contains_key(b"CFF2");
    if !outlines {
        return Err("no outlines (glyf and loca, CFF or CFF2)".into());
    }
    Ok(())
}

/// The file at `path` read, without following a link, once (what is checked is what is written),
/// and checked.
pub fn read_checked(path: &Path) -> Result<(Vec<u8>, Checked), Refusal> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { Refusal::NotThere } else { Refusal::Io(e.to_string()) })?;
    if !meta.is_file() {
        return Err(Refusal::NotAFile);
    }
    if meta.len() > MAX_FILE {
        return Err(Refusal::TooBig(meta.len()));
    }
    let mut data = Vec::new();
    let f = std::fs::File::open(path).map_err(|e| Refusal::Io(e.to_string()))?;
    // read at most one byte past the limit: a file that grew after its size was read is still refused
    std::io::Read::read_to_end(&mut std::io::Read::take(f, MAX_FILE + 1), &mut data).map_err(|e| Refusal::Io(e.to_string()))?;
    let c = check(&data)?;
    Ok((data, c))
}

/// The person's own fonts folder: `$XDG_DATA_HOME/fonts`, else `~/.local/share/fonts` (where
/// [`crate::system::installed`] looks). None with neither variable.
pub fn person_folder() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    env("XDG_DATA_HOME").map(|d| d.join("fonts")).or_else(|| env("HOME").map(|h| h.join(".local/share/fonts")))
}

/// A file's name for family `family` and extension `ext`: letters, digits (Thai's too), `-` and
/// `_`, spaces as `-`, at most [`MAX_NAME`] letters; `font` when nothing is left.
pub fn file_name(family: &str, ext: &str) -> String {
    let mut s: String = family.trim().chars().map(|c| if c == ' ' { '-' } else { c }).filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || ('\u{0E00}'..='\u{0E7F}').contains(c)).take(MAX_NAME).collect();
    s = s.trim_matches('-').to_string();
    if s.is_empty() || s.starts_with('.') {
        s = "font".into();
    }
    format!("{s}.{ext}")
}

/// The checked bytes `data` installed into `dir` (made when not there), unless a family of it is
/// among `installed`. The file's path.
pub fn install(data: &[u8], c: &Checked, dir: &Path, installed: &[FontName]) -> Result<PathBuf, Refusal> {
    if let Some(f) = c.families.iter().find(|f| installed.iter().any(|i| i.family.eq_ignore_ascii_case(f))) {
        return Err(Refusal::Already(f.clone()));
    }
    let io = |e: std::io::Error| Refusal::Io(thai_io(&e));
    std::fs::create_dir_all(dir).map_err(io)?;
    let name = file_name(&c.families[0], c.ext);
    let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, c.ext));
    let target = (1..=100).map(|k| dir.join(if k == 1 { name.clone() } else { format!("{stem}-{k}.{ext}") })).find(|p| std::fs::symlink_metadata(p).is_err()).ok_or_else(|| Refusal::Io("มีไฟล์ชื่อนี้มากเกินไป".into()))?;
    let part = dir.join(format!(".{}.part", target.file_name().and_then(|n| n.to_str()).unwrap_or("font")));
    let _ = std::fs::remove_file(&part);
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&part)?;
        f.write_all(data)?;
        f.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o644))?;
        }
        std::fs::rename(&part, &target)
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&part);
        return Err(io(e));
    }
    Ok(target)
}

/// The font files under `dir` (its folders too, as [`crate::system::installed`] walks them),
/// each with its families: the fonts a person may take out of that folder.
pub fn files_in(dir: &Path) -> Vec<(PathBuf, Vec<String>)> {
    crate::system::font_files(&[dir.to_path_buf()], 2000).into_iter().filter_map(|p| {
        let names = crate::system::read_names(&p);
        (!names.is_empty()).then(|| {
            let mut fam: Vec<String> = Vec::new();
            for n in names {
                if !fam.iter().any(|f| f.eq_ignore_ascii_case(&n.family)) {
                    fam.push(n.family);
                }
            }
            (p, fam)
        })
    }).collect()
}

/// Family `family`'s files taken out of `dir` (only those inside it, never by a link): how many.
/// [`Refusal::NotYours`] when it has none there (a font of the CD's, or of the other folder).
pub fn remove_family(family: &str, dir: &Path) -> Result<usize, Refusal> {
    let files: Vec<PathBuf> = files_in(dir).into_iter().filter(|(_, f)| f.iter().any(|g| g.eq_ignore_ascii_case(family.trim()))).map(|(p, _)| p).collect();
    if files.is_empty() {
        return Err(Refusal::NotYours);
    }
    let mut n = 0;
    for p in &files {
        remove(p, dir)?;
        n += 1;
    }
    Ok(n)
}

/// The font file `path` taken out, when it is a file (not a link) inside `dir`.
pub fn remove(path: &Path, dir: &Path) -> Result<(), Refusal> {
    let real_dir = std::fs::canonicalize(dir).map_err(|_| Refusal::NotYours)?;
    let meta = std::fs::symlink_metadata(path).map_err(|_| Refusal::NotThere)?;
    if !meta.is_file() {
        return Err(Refusal::NotAFile);
    }
    let real = std::fs::canonicalize(path).map_err(|_| Refusal::NotThere)?;
    if !real.starts_with(&real_dir) || real == real_dir {
        return Err(Refusal::NotYours);
    }
    std::fs::remove_file(&real).map_err(|e| Refusal::Io(thai_io(&e)))
}

/// The system's refusal in Thai.
fn thai_io(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "ไม่มีสิทธิ์เขียนที่นี่".into(),
        std::io::ErrorKind::StorageFull => "ดิสก์เต็ม".into(),
        std::io::ErrorKind::NotFound => "ไม่พบโฟลเดอร์".into(),
        _ if e.raw_os_error() == Some(28) => "ดิสก์เต็ม".into(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sarabun() -> Option<Vec<u8>> {
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/google-thai/sarabun/Sarabun-Regular.ttf")).ok()
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("phai-font-install-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// A real font passes; every way of being broken is refused, never a panic.
    #[test]
    fn a_font_is_checked_before_it_is_installed() {
        let Some(good) = sarabun() else { return eprintln!("skipped: no Sarabun here") };
        let c = check(&good).unwrap();
        assert_eq!((c.families.as_slice(), c.thai, c.fonts, c.ext), (&["Sarabun".to_string()][..], true, 1, "ttf"));
        assert_eq!(check(b""), Err(Refusal::NotAFont));
        assert_eq!(check(b"MZ\x90\x00 a Windows .fon"), Err(Refusal::NotAFont));
        assert_eq!(check(b"PK\x03\x04zip"), Err(Refusal::NotAFont));
        assert!(matches!(check(&good[..good.len() / 2]), Err(Refusal::Broken(_))), "cut in half");
        assert!(matches!(check(&good[..12]), Err(Refusal::Broken(_))), "the directory cut short");
        // a table pointing past the end
        let mut bad = good.clone();
        bad[12 + 8..12 + 12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(check(&bad), Err(Refusal::Broken(_))));
        // head's magic number changed
        let n = u16::from_be_bytes([good[4], good[5]]) as usize;
        let head = (0..n).map(|i| 12 + 16 * i).find(|&r| &good[r..r + 4] == b"head").unwrap();
        let off = u32::from_be_bytes(good[head + 8..head + 12].try_into().unwrap()) as usize;
        let mut bad = good.clone();
        bad[off + 12] ^= 0xFF;
        assert_eq!(check(&bad), Err(Refusal::Broken("head's magic number is wrong".into())));
        // cmap renamed: no Unicode map left
        let cm = (0..n).map(|i| 12 + 16 * i).find(|&r| &good[r..r + 4] == b"cmap").unwrap();
        let mut bad = good.clone();
        bad[cm..cm + 4].copy_from_slice(b"cmaq");
        assert!(matches!(check(&bad), Err(Refusal::Broken(_))));
        // a table twice
        let mut bad = good.clone();
        let (a, b) = (12, 12 + 16);
        let rec: Vec<u8> = bad[a..a + 16].to_vec();
        bad[b..b + 16].copy_from_slice(&rec);
        assert!(matches!(check(&bad), Err(Refusal::Broken(_))));
        // collections: no fonts, too many, an offset past the end
        let mut ttc = b"ttcf\x00\x01\x00\x00".to_vec();
        assert!(matches!(check(&[ttc.clone(), 0u32.to_be_bytes().to_vec()].concat()), Err(Refusal::Broken(_))));
        assert!(matches!(check(&[ttc.clone(), 100_000u32.to_be_bytes().to_vec()].concat()), Err(Refusal::Broken(_))));
        ttc.extend(1u32.to_be_bytes());
        ttc.extend(u32::MAX.to_be_bytes());
        assert!(matches!(check(&ttc), Err(Refusal::Broken(_))));
        // every byte of the first kilobyte changed in turn: refused or read, never a panic
        for i in (0..good.len().min(1024)).step_by(3) {
            let mut b = good.clone();
            b[i] = b[i].wrapping_add(0x5A);
            let _ = check(&b);
        }
    }

    /// Installed once into a folder, found there, refused the second time, taken out; a link and a
    /// file outside the folder are never taken out; a name made safe.
    #[test]
    fn installed_refused_twice_and_taken_out() {
        let Some(good) = sarabun() else { return eprintln!("skipped: no Sarabun here") };
        let dir = scratch("a");
        let c = check(&good).unwrap();
        let p = install(&good, &c, &dir, &[]).unwrap();
        assert_eq!(p, dir.join("Sarabun.ttf"));
        assert_eq!(std::fs::read(&p).unwrap(), good, "the bytes checked are the bytes written");
        assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part")), "no .part left");
        let found = crate::system::read_names(&p);
        assert_eq!(found[0].family, "Sarabun");
        // installed already (as the machine's list has it)
        assert_eq!(install(&good, &c, &dir, &found), Err(Refusal::Already("Sarabun".into())));
        // the same name free again with -2 (another family of the same file name)
        let p2 = install(&good, &c, &dir, &[]).unwrap();
        assert_eq!(p2, dir.join("Sarabun-2.ttf"));
        assert_eq!(files_in(&dir).len(), 2);
        assert_eq!(remove_family("sarabun", &dir), Ok(2));
        assert!(files_in(&dir).is_empty());
        assert_eq!(remove_family("Sarabun", &dir), Err(Refusal::NotYours), "nothing of it left there");
        // a file outside the folder
        let outside = scratch("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("x.ttf"), &good).unwrap();
        assert_eq!(remove(&outside.join("x.ttf"), &dir), Err(Refusal::NotYours));
        assert!(outside.join("x.ttf").exists());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("x.ttf"), dir.join("link.ttf")).unwrap();
            assert_eq!(remove(&dir.join("link.ttf"), &dir), Err(Refusal::NotAFile), "a link is not followed");
            assert!(matches!(read_checked(&dir.join("link.ttf")), Err(Refusal::NotAFile)));
        }
        assert!(matches!(read_checked(&dir), Err(Refusal::NotAFile)));
        assert!(matches!(read_checked(&dir.join("none.ttf")), Err(Refusal::NotThere)));
        assert_eq!(file_name("TH Sarabun New", "ttf"), "TH-Sarabun-New.ttf");
        assert_eq!(file_name("../../etc/passwd", "ttf"), "etcpasswd.ttf");
        assert_eq!(file_name("ฟอนต์ ไทย", "otf"), "ฟอนต์-ไทย.otf");
        assert_eq!(file_name("...", "ttf"), "font.ttf");
        assert_eq!(file_name(&"ก".repeat(500), "ttf").chars().count(), MAX_NAME + 4);
        assert!(Refusal::TooBig(70 << 20).thai("a.ttf").contains("70 MB"));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    /// The folders' stamp changes when a font is put in a folder or a folder inside it, and not
    /// otherwise.
    #[test]
    fn the_stamp_changes_with_what_is_installed() {
        let dir = scratch("stamp");
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        let s0 = crate::system::stamp_of_for_tests(&[dir.clone()]);
        assert_eq!(s0, crate::system::stamp_of_for_tests(&[dir.clone()]), "unchanged, the same");
        // file systems keep times to a second or finer; wait past it
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(dir.join("inner").join("a.ttf"), b"x").unwrap();
        let s1 = crate::system::stamp_of_for_tests(&[dir.clone()]);
        assert_ne!(s0, s1, "a file put in a folder inside");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(dir.join("b.ttf"), b"x").unwrap();
        assert_ne!(s1, crate::system::stamp_of_for_tests(&[dir.clone()]), "a file put in the folder");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
