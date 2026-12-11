//! The fonts installed on this machine, for a font menu (a word processor's "All Fonts") and for
//! drawing a name in its own face ([`find`]): every family
//! once, sorted without regard to case, Thai and Latin names alike, each with whether it has Thai.
//!
//! Where: Windows' `%WINDIR%\Fonts`, the user's `%LOCALAPPDATA%\Microsoft\Windows\Fonts` and the fonts Office fetched (`...\Microsoft\FontCache\4\CloudFonts`); other
//! systems `/usr/share/fonts`, `/usr/local/share/fonts`, `~/.local/share/fonts` (or
//! `$XDG_DATA_HOME/fonts`) and `~/.fonts`, with their subfolders. The walk is bounded: links to
//! folders are not followed (so no loops; a link to a file is read), at most 16 folders deep, at
//! most 10,000 font files read and 200,000 entries looked at.
//!
//! What: written from the OpenType specification (1.9, "The OpenType font file", `name`, `OS/2`).
//! A file is a font by its first four bytes (0x00010000, `OTTO`, `true`, or a TrueType Collection
//! `ttcf` whose every font is read), not by its name: `.fon` files (they begin `MZ`) and anything
//! else are skipped; only `.ttf .otf .ttc .otc` are opened at all. Only what is needed is read,
//! by seeking: the table directory, the `name` records, the one string chosen and the first 64
//! bytes of `OS/2`, and in `cmap` the one place ก would be; never a whole file (Windows has fonts of 20 MB and more, mingliub.ttc 37 MB).
//! Every offset and length is checked against the table and the file; a broken, truncated or odd
//! file gives no names and never panics; names are at most 128 characters.
//!
//! The family is name ID 16 (typographic family) when there is one, else ID 1; of its records
//! Windows' Unicode (platform 3, encoding 1 or 10) in US English (0x0409) first, then any other
//! Windows record, then Unicode platform 0, then Macintosh Roman (platform 1, encoding 0). Thai is
//! what the `cmap` draws: ก (U+0E01) has a glyph; only when the font has no `cmap` that can be read
//! is `OS/2`'s `ulUnicodeRange1` bit 24 (Thai, U+0E00-U+0E7F) taken instead, because the bit alone
//! says too much (Carlito and Cascadia Code set it for the baht sign ฿ alone).
//!
//! Of a family's files the one kept as its `path` is its regular face (upright, not bold, weight
//! nearest 400, then `fsSelection` REGULAR), so the menu can draw the name in its own font.
//!
//! Measured on the owner's machine (2026-12-07, Windows 11, 22 threads; 391 font files, 371 in
//! C:\Windows\Fonts and 20 in the user's folder; 435 faces, 208 families, 18 with Thai):
//! `installed()` takes 15-70 ms in a release build and 13-70 ms in a debug build (five runs each,
//! three times, with other sessions building beside it); the time is opening the files, not
//! reading them, so it was 60-90 ms on one thread and the files are now read on up to eight.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// One family of fonts as the font menu lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontName {
    /// The family's name: name ID 16 when the font has one, else ID 1.
    pub family: String,
    /// Whether the font draws Thai (its `cmap` maps ก U+0E01; without a `cmap` that can be read,
    /// `OS/2` `ulUnicodeRange1` bit 24); for a family, any of its faces.
    pub thai: bool,
    /// The file the face is in (for a family, its regular face).
    pub path: PathBuf,
    /// Which font of a collection (`.ttc`, `.otc`) the face is; 0 for a file of one font.
    pub index: u32,
}

/// One face of a family (regular, bold, italic...), for drawing a run in the face its document
/// asks for ([`installed_faces`], [`find_face`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceName {
    /// The family as [`FontName::family`] has it (name ID 16, else 1).
    pub family: String,
    /// Name ID 1 when the face has a typographic family too ("Sarabun Light" of "Sarabun"): a
    /// document may name either.
    pub legacy: Option<String>,
    pub path: PathBuf,
    pub index: u32,
    /// `OS/2` usWeightClass (400 regular, 700 bold).
    pub weight: u16,
    /// fsSelection ITALIC or OBLIQUE.
    pub italic: bool,
}

/// The font files of these kinds are opened; everything else is never read.
const EXTENSIONS: [&str; 4] = ["ttf", "otf", "ttc", "otc"];
/// At most this many font files are read, this many folder entries looked at, folders this deep.
const MAX_FILES: usize = 10_000;
const MAX_ENTRIES: usize = 200_000;
const MAX_DEPTH: usize = 16;
/// A collection's fonts read at most (real ones have up to a few dozen).
const MAX_FACES: u32 = 256;
/// A font's tables at most (real ones have up to about 50; the format allows 65,535).
const MAX_TABLES: usize = 4096;
/// A family name's length at most, in characters, and the bytes read for it.
const MAX_NAME_CHARS: usize = 128;
const MAX_NAME_BYTES: usize = 512;

const TAG_TTCF: u32 = u32::from_be_bytes(*b"ttcf");
const TAG_OTTO: u32 = u32::from_be_bytes(*b"OTTO");
const TAG_TRUE: u32 = u32::from_be_bytes(*b"true");
const SFNT_1: u32 = 0x0001_0000;

/// Every font family installed on this machine, each once, sorted without regard to case.
pub fn installed() -> Vec<FontName> {
    scan(&roots(), MAX_FILES)
}

/// Every face installed on this machine (each family's regular, bold, italic...), sorted by
/// family without regard to case, then weight, upright first.
pub fn installed_faces() -> Vec<FaceName> {
    faces_under(&roots(), MAX_FILES)
}

/// Every face in these folders, sorted as [`installed_faces`] sorts them.
fn faces_under(roots: &[PathBuf], limit: usize) -> Vec<FaceName> {
    let files = font_files(roots, limit);
    let mut out: Vec<FaceName> = read_all(&files).into_iter().map(|(path, f)| FaceName { family: f.family, legacy: f.legacy, path: path.to_path_buf(), index: f.index, weight: f.weight, italic: f.italic }).collect();
    out.sort_by(|a, b| a.family.to_lowercase().cmp(&b.family.to_lowercase()).then(a.weight.cmp(&b.weight)).then(a.italic.cmp(&b.italic)).then(a.path.cmp(&b.path)).then(a.index.cmp(&b.index)));
    out
}

/// The face of family `name` (case not minded; its family or its name ID 1) nearest to bold
/// (weight 700, else 400) and italic: a face of the right slant first, then the nearest weight.
/// The face found may be upright or regular when the family has no other: the caller makes up
/// what is missing (a made-up italic or bold), as Word does.
pub fn find_face<'a>(faces: &'a [FaceName], name: &str, bold: bool, italic: bool) -> Option<&'a FaceName> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let want = if bold { 700 } else { 400 };
    // a face whose own family (ID 1) is another name ("Arial Narrow", "Arial Black" of "Arial")
    // only when the family has nothing nearer: asked for Arial, Word draws Arial, not its narrow face
    let other = |f: &FaceName| f.legacy.as_deref().is_some_and(|l| !l.eq_ignore_ascii_case(name));
    let score = |f: &FaceName| u32::from(f.italic != italic) * 10_000 + u32::from(other(f)) * 1_500 + u32::from(f.weight.abs_diff(want)) * 2 + u32::from(f.weight < want && bold);
    let of = |f: &&FaceName| f.family.eq_ignore_ascii_case(name);
    let by_legacy = |f: &&FaceName| f.legacy.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(name));
    // the typographic family first ("Sarabun" with all its weights), else the faces whose own
    // family is that name ("Sarabun Light")
    faces.iter().filter(of).min_by_key(|f| score(f)).or_else(|| faces.iter().filter(by_legacy).min_by_key(|f| score(f)))
}

/// The family named `name` (case not minded) among `fonts` ([`installed`]'s list): its regular
/// face's file and place in it. Lifted from ใบไผ่ (Phai Office, 2026-12-07), whose font menu draws
/// each name in its own face.
pub fn find<'a>(fonts: &'a [FontName], name: &str) -> Option<&'a FontName> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    fonts.iter().find(|f| f.family.eq_ignore_ascii_case(name))
}

/// The fonts in one file, one for each font in it (a collection has several, which may share a
/// family). Nothing when it is not an OpenType or TrueType file, or is broken.
pub fn read_names(path: &Path) -> Vec<FontName> {
    let Some(mut src) = FileSource::open(path) else { return Vec::new() };
    faces(&mut src).into_iter().map(|f| FontName { family: f.family, thai: f.thai, path: path.to_path_buf(), index: f.index }).collect()
}

/// The folders of fonts programs brought ([`add_folder`]), looked in after the system's own.
static BROUGHT: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// At most this many folders brought: a program that adds one each time it opens a document must not
/// make every list of the fonts longer without end.
const MAX_BROUGHT: usize = 32;

/// A folder of fonts a program brings beside it (ใบไผ่'s fonts as wide as Microsoft's: Liberation,
/// Carlito, Caladea, phai-os assets/fonts/office), found by [`installed`] and [`installed_faces`]
/// after the system's own folders, as if installed: each file read only when it is drawn. Lists made
/// before are not changed (a program adds its folders at its start). False, and nothing kept, for a
/// folder that is not there, one given already, or past [`MAX_BROUGHT`].
pub fn add_folder(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut b = BROUGHT.lock().unwrap_or_else(|e| e.into_inner());
    if b.contains(&real) || b.len() >= MAX_BROUGHT {
        return false;
    }
    b.push(real);
    true
}

/// The fonts of a file's bytes, as [`read_names`] reads them from a file: (family, whether it
/// draws Thai, its place in a collection). Nothing for bytes that are no font.
pub(crate) fn names_in(data: &[u8]) -> Vec<(String, bool, u32)> {
    faces(&mut Bytes(data)).into_iter().map(|f| (f.family, f.thai, f.index)).collect()
}

/// The folders fonts are installed in, as [`installed`] looks in them (the system's, the person's,
/// then the folders programs brought).
pub fn folders() -> Vec<PathBuf> {
    roots()
}

/// At most this many folders inside each fonts folder are looked at by [`stamp`].
const STAMP_SUBFOLDERS: usize = 64;

/// A number that changes when a font is put in or taken out of a fonts folder (or one folder
/// inside it): each folder's modification time, which a file made, renamed or removed in it
/// changes. Cheap (a few dozen `stat`s), so a program asks it at most once a second and reads its
/// list of fonts again only when it changed (the font installed shows at once, no restart).
pub fn stamp() -> u64 {
    stamp_of(&roots())
}

#[cfg(test)]
pub(crate) fn stamp_of_for_tests(roots: &[PathBuf]) -> u64 {
    stamp_of(roots)
}

fn stamp_of(roots: &[PathBuf]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let time = |p: &Path, h: &mut std::collections::hash_map::DefaultHasher| {
        let m = std::fs::metadata(p).ok();
        m.as_ref().map(|m| m.is_dir()).hash(h);
        m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).hash(h);
    };
    for root in roots {
        root.hash(&mut h);
        time(root, &mut h);
        let Ok(list) = std::fs::read_dir(root) else { continue };
        let mut subs: Vec<PathBuf> = list.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).take(STAMP_SUBFOLDERS * 4).collect();
        subs.sort();
        for d in subs.iter().take(STAMP_SUBFOLDERS) {
            d.hash(&mut h);
            time(d, &mut h);
        }
    }
    h.finish()
}

/// The folders fonts are installed in, on this system.
fn roots() -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut r = Vec::new();
    if cfg!(windows) {
        let windir = env("WINDIR").or_else(|| env("SystemRoot")).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        r.push(windir.join("Fonts"));
        if let Some(local) = env("LOCALAPPDATA") {
            r.push(local.join(r"Microsoft\Windows\Fonts"));
            // the fonts Office fetched when a document asked for them (Aptos, TH SarabunPSK...):
            // Word draws with them, so a document that names them is drawn with them here too
            r.push(local.join(r"Microsoft\FontCache\4\CloudFonts"));
        }
    } else {
        r.push(PathBuf::from("/usr/share/fonts"));
        r.push(PathBuf::from("/usr/local/share/fonts"));
        let home = env("HOME");
        match (env("XDG_DATA_HOME"), &home) {
            (Some(data), _) => r.push(data.join("fonts")),
            (None, Some(h)) => r.push(h.join(".local/share/fonts")),
            _ => {}
        }
        if let Some(h) = home {
            r.push(h.join(".fonts"));
        }
    }
    r.extend(BROUGHT.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
    r
}

/// Every family in these folders, each once, sorted; at most `limit` font files read.
fn scan(roots: &[PathBuf], limit: usize) -> Vec<FontName> {
    // the key is the family in lower case, so "Segoe UI" and "Segoe Ui" are one family
    let mut by: HashMap<String, (FontName, u32)> = HashMap::new();
    let files = font_files(roots, limit);
    for (path, f) in read_all(&files) {
        let key = f.family.to_lowercase();
        match by.get_mut(&key) {
            Some((name, best)) => {
                name.thai |= f.thai;
                if f.plain < *best {
                    (name.path, name.index, *best) = (path.to_path_buf(), f.index, f.plain);
                }
            }
            None => {
                let name = FontName { family: f.family, thai: f.thai, path: path.to_path_buf(), index: f.index };
                by.insert(key, (name, f.plain));
            }
        }
    }
    let mut out: Vec<(String, FontName)> = by.into_iter().map(|(k, (n, _))| (k, n)).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.family.cmp(&b.1.family)));
    out.into_iter().map(|(_, n)| n).collect()
}

/// Every face of these files, in the files' order. Opening a file is most of the time (on Windows
/// about 0.1 ms each, its virus scanner looking first), so the files are shared among up to eight
/// threads, each reading a run of them; the order is kept, so the result does not depend on which
/// thread finishes first.
fn read_all(files: &[PathBuf]) -> Vec<(&Path, Face)> {
    let read = |run: &[PathBuf]| -> Vec<(usize, Face)> {
        let mut out = Vec::new();
        for (i, p) in run.iter().enumerate() {
            if let Some(mut src) = FileSource::open(p) {
                out.extend(faces(&mut src).into_iter().map(|f| (i, f)));
            }
        }
        out
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    // a few files are not worth a thread
    let per = files.len().div_ceil(threads).max(32);
    let runs: Vec<&[PathBuf]> = files.chunks(per).collect();
    let done: Vec<Vec<(usize, Face)>> = if runs.len() <= 1 {
        runs.iter().map(|r| read(r)).collect()
    } else {
        std::thread::scope(|sc| {
            let handles: Vec<_> = runs.iter().map(|r| sc.spawn(|| read(r))).collect();
            // a thread that could not finish (it cannot panic on a font, but if it did) gives nothing
            handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
        })
    };
    let mut out = Vec::new();
    for (k, faces) in done.into_iter().enumerate() {
        out.extend(faces.into_iter().map(|(i, f)| (files[k * per + i].as_path(), f)));
    }
    out
}

/// The font files under these folders, sorted (so which file a family keeps does not depend on the
/// order the system lists them in), at most `limit` of them.
pub(crate) fn font_files(roots: &[PathBuf], limit: usize) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut seen_roots = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = Vec::new();
    for root in roots {
        // the same folder named twice (a link, a variable pointing at the other) is walked once
        let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        if !seen_roots.contains(&real) {
            seen_roots.push(real);
            stack.push((root.clone(), 0));
        }
    }
    let mut entries = 0usize;
    'walk: while let Some((dir, depth)) = stack.pop() {
        let Ok(list) = std::fs::read_dir(&dir) else { continue };
        for e in list.flatten() {
            entries += 1;
            if entries > MAX_ENTRIES || files.len() >= limit {
                break 'walk;
            }
            // the entry's own kind: a link is a link here, never what it points at
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            if kind.is_dir() {
                if depth < MAX_DEPTH {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            let font_ext = path.extension().and_then(|x| x.to_str()).is_some_and(|x| EXTENSIONS.iter().any(|f| x.eq_ignore_ascii_case(f)));
            // a link to a file is read, a link to a folder is not followed (it may make a loop)
            if font_ext && (kind.is_file() || (kind.is_symlink() && path.is_file())) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// Where the bytes come from: a file, read by seeking, or bytes in memory (the tests).
trait Source {
    fn size(&self) -> u64;
    fn read_into(&mut self, at: u64, buf: &mut [u8]) -> bool;
    /// `n` bytes at `at`, or nothing when any of them is past the end.
    fn read(&mut self, at: u64, n: usize) -> Option<Vec<u8>> {
        let end = at.checked_add(n as u64)?;
        if end > self.size() {
            return None;
        }
        let mut b = vec![0; n];
        self.read_into(at, &mut b).then_some(b)
    }
}

struct FileSource {
    file: File,
    size: u64,
}

impl FileSource {
    fn open(path: &Path) -> Option<FileSource> {
        let file = File::open(path).ok()?;
        let meta = file.metadata().ok()?;
        meta.is_file().then(|| FileSource { size: meta.len(), file })
    }
}

impl Source for FileSource {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_into(&mut self, at: u64, buf: &mut [u8]) -> bool {
        self.file.seek(SeekFrom::Start(at)).is_ok() && self.file.read_exact(buf).is_ok()
    }
}

struct Bytes<'a>(&'a [u8]);

impl Source for Bytes<'_> {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_into(&mut self, at: u64, buf: &mut [u8]) -> bool {
        let Ok(at) = usize::try_from(at) else { return false };
        match self.0.get(at..at.saturating_add(buf.len())) {
            Some(b) if b.len() == buf.len() => {
                buf.copy_from_slice(b);
                true
            }
            _ => false,
        }
    }
}

/// One font of a file.
struct Face {
    family: String,
    /// Name ID 1 when it differs from `family` (which is ID 16).
    legacy: Option<String>,
    thai: bool,
    index: u32,
    weight: u16,
    italic: bool,
    /// How far from the family's regular face it is: 0 is the regular face, more is bolder,
    /// lighter or slanted (10,000 when the font does not say).
    plain: u32,
}

fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Every font in the file: one, or each of a collection's.
fn faces<S: Source>(s: &mut S) -> Vec<Face> {
    let Some(head) = s.read(0, 12) else { return Vec::new() };
    match be32(&head, 0) {
        TAG_TTCF => {
            // TTCHeader: ttcTag, majorVersion (1 or 2), minorVersion, numFonts, offsets[numFonts]
            if !matches!(be16(&head, 4), 1 | 2) {
                return Vec::new();
            }
            let n = be32(&head, 8).min(MAX_FACES) as usize;
            let Some(offsets) = s.read(12, n * 4) else { return Vec::new() };
            (0..n).filter_map(|i| face(s, u64::from(be32(&offsets, i * 4)), i as u32)).collect()
        }
        SFNT_1 | TAG_OTTO | TAG_TRUE => face(s, 0, 0).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The font whose table directory is at `at`; its tables' offsets are from the start of the file,
/// in a collection too.
fn face<S: Source>(s: &mut S, at: u64, index: u32) -> Option<Face> {
    let dir = s.read(at, 12)?;
    if !matches!(be32(&dir, 0), SFNT_1 | TAG_OTTO | TAG_TRUE) {
        return None;
    }
    let n = be16(&dir, 4) as usize;
    if n == 0 || n > MAX_TABLES {
        return None;
    }
    let records = s.read(at + 12, n * 16)?;
    let (mut name, mut os2, mut cmap) = (None, None, None);
    for r in records.as_chunks::<16>().0 {
        let (off, len) = (u64::from(be32(r, 8)), u64::from(be32(r, 12)));
        if off.checked_add(len).is_none_or(|end| end > s.size()) {
            continue;
        }
        match &r[0..4] {
            b"name" if name.is_none() => name = Some((off, len)),
            b"OS/2" if os2.is_none() => os2 = Some((off, len)),
            b"cmap" if cmap.is_none() => cmap = Some((off, len)),
            _ => {}
        }
    }
    let (off, len) = name?;
    let family = family(s, off, len, &[16, 1])?;
    let legacy = family_id(s, off, len, 1).filter(|l| !l.eq_ignore_ascii_case(&family));
    let (claims, plain, weight, italic) = os2.and_then(|(off, len)| style(s, off, len)).unwrap_or((false, 10_000, 400, false));
    // the bit is what the font says; its cmap is what it draws (Carlito and Cascadia Code set the
    // bit for the baht sign alone): Thai when ก (U+0E01) has a glyph, the bit only when the cmap
    // cannot be read
    let thai = cmap.and_then(|(off, len)| maps(s, off, len, 0x0E01)).unwrap_or(claims);
    Some(Face { family, legacy, thai, index, plain, weight, italic })
}

/// The name of ID `id` alone (1: the family a face belongs to without the typographic grouping).
fn family_id<S: Source>(s: &mut S, off: u64, len: u64, id: u16) -> Option<String> {
    family(s, off, len, &[id])
}

/// The family's name from the `name` table at `off`, `len` bytes long: the first of the name IDs
/// `ids` it has.
fn family<S: Source>(s: &mut S, off: u64, len: u64, ids: &[u16]) -> Option<String> {
    // naming table: version, count, storageOffset, then count records of six u16s:
    // platformID, encodingID, languageID, nameID, length, stringOffset (from storageOffset)
    if len < 6 {
        return None;
    }
    let head = s.read(off, 6)?;
    let storage = u64::from(be16(&head, 4));
    let count = (be16(&head, 2) as usize).min(((len - 6) / 12) as usize);
    let recs = s.read(off + 6, count * 12)?;
    for &id in ids {
        let mut found: Vec<(u8, usize)> =
            recs.as_chunks::<12>().0.iter().enumerate().filter(|(_, r)| be16(*r, 6) == id).filter_map(|(i, r)| rank(be16(r, 0), be16(r, 2), be16(r, 4)).map(|k| (k, i))).collect();
        found.sort_unstable();
        for (_, i) in found {
            let r = &recs[i * 12..i * 12 + 12];
            let (platform, n, at) = (be16(r, 0), be16(r, 8) as u64, u64::from(be16(r, 10)));
            // the string lies wholly in the table, or it is not read at all
            let start = storage + at;
            if start + n > len {
                continue;
            }
            let Some(bytes) = s.read(off + start, (n as usize).min(MAX_NAME_BYTES)) else { continue };
            let text = if platform == 1 { mac_roman(&bytes) } else { utf16be(&bytes) };
            if let Some(t) = clean(&text) {
                return Some(t);
            }
        }
    }
    None
}

/// Which records are wanted most (lower first); None for those whose encoding is not read.
fn rank(platform: u16, encoding: u16, language: u16) -> Option<u8> {
    match (platform, encoding) {
        (3, 1 | 10) if language == 0x0409 => Some(0),
        (3, 1 | 10) => Some(1),
        // Windows' symbol fonts and the East Asian encodings: their names are UTF-16BE too
        (3, _) if language == 0x0409 => Some(2),
        (3, _) => Some(3),
        (0, _) => Some(4),
        (1, 0) if language == 0 => Some(5),
        (1, 0) => Some(6),
        _ => None,
    }
}

fn utf16be(b: &[u8]) -> String {
    let units = b.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c));
    char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect()
}

/// Mac OS Roman's upper half (0x80-0xFF), as Unicode's mapping table for it gives.
const MAC_ROMAN: [u16; 128] = [
    0x00C4, 0x00C5, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00DC, 0x00E1, 0x00E0, 0x00E2, 0x00E4, 0x00E3, 0x00E5, 0x00E7, 0x00E9, 0x00E8, //
    0x00EA, 0x00EB, 0x00ED, 0x00EC, 0x00EE, 0x00EF, 0x00F1, 0x00F3, 0x00F2, 0x00F4, 0x00F6, 0x00F5, 0x00FA, 0x00F9, 0x00FB, 0x00FC, //
    0x2020, 0x00B0, 0x00A2, 0x00A3, 0x00A7, 0x2022, 0x00B6, 0x00DF, 0x00AE, 0x00A9, 0x2122, 0x00B4, 0x00A8, 0x2260, 0x00C6, 0x00D8, //
    0x221E, 0x00B1, 0x2264, 0x2265, 0x00A5, 0x00B5, 0x2202, 0x2211, 0x220F, 0x03C0, 0x222B, 0x00AA, 0x00BA, 0x03A9, 0x00E6, 0x00F8, //
    0x00BF, 0x00A1, 0x00AC, 0x221A, 0x0192, 0x2248, 0x2206, 0x00AB, 0x00BB, 0x2026, 0x00A0, 0x00C0, 0x00C3, 0x00D5, 0x0152, 0x0153, //
    0x2013, 0x2014, 0x201C, 0x201D, 0x2018, 0x2019, 0x00F7, 0x25CA, 0x00FF, 0x0178, 0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02, //
    0x2021, 0x00B7, 0x201A, 0x201E, 0x2030, 0x00C2, 0x00CA, 0x00C1, 0x00CB, 0x00C8, 0x00CD, 0x00CE, 0x00CF, 0x00CC, 0x00D3, 0x00D4, //
    0xF8FF, 0x00D2, 0x00DA, 0x00DB, 0x00D9, 0x0131, 0x02C6, 0x02DC, 0x00AF, 0x02D8, 0x02D9, 0x02DA, 0x00B8, 0x02DD, 0x02DB, 0x02C7, //
];

fn mac_roman(b: &[u8]) -> String {
    b.iter().map(|&c| if c < 0x80 { char::from(c) } else { char::from_u32(u32::from(MAC_ROMAN[usize::from(c - 0x80)])).unwrap_or('\u{FFFD}') }).collect()
}

/// The name as the menu shows it: no control characters, no characters that could not be read,
/// no spaces at either end, at most MAX_NAME_CHARS long; nothing when nothing is left.
fn clean(s: &str) -> Option<String> {
    let t: String = s.chars().filter(|c| !c.is_control() && *c != '\u{FFFD}').take(MAX_NAME_CHARS).collect();
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Whether the `cmap` at `off`, `len` bytes long, gives character `c` a glyph; None when it has
/// no Unicode subtable this reads (formats 4, 6 and 12).
fn maps<S: Source>(s: &mut S, off: u64, len: u64, c: u32) -> Option<bool> {
    // every read lies wholly inside the table
    let mut at = |s: &mut S, rel: u64, n: usize| -> Option<Vec<u8>> {
        if rel.checked_add(n as u64)? > len {
            return None;
        }
        s.read(off + rel, n)
    };
    // cmap header: version, numTables, then numTables (platformID, encodingID, offset) records
    let head = at(s, 0, 4)?;
    let n = be16(&head, 2) as usize;
    let recs = at(s, 4, n * 8)?;
    // Unicode's full range first, then the Basic Multilingual Plane
    for want in [(3, 10), (0, 6), (0, 4), (3, 1), (0, 3), (0, 2), (0, 1), (0, 0)] {
        for r in recs.as_chunks::<8>().0 {
            if (be16(r, 0), be16(r, 2)) != want {
                continue;
            }
            let sub = u64::from(be32(r, 4));
            let Some(format) = at(s, sub, 2).map(|b| be16(&b, 0)) else { continue };
            let found = match format {
                4 => format4(s, &mut at, sub, c),
                6 => format6(s, &mut at, sub, c),
                12 => format12(s, &mut at, sub, c),
                _ => None,
            };
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

type At<'a, S> = dyn FnMut(&mut S, u64, usize) -> Option<Vec<u8>> + 'a;

/// Format 4 (segments of the Basic Multilingual Plane): the segment `c` would be in, read alone.
fn format4<S: Source>(s: &mut S, at: &mut At<S>, sub: u64, c: u32) -> Option<bool> {
    // format, length, language, segCountX2, searchRange, entrySelector, rangeShift, endCode[],
    // reservedPad, startCode[], idDelta[], idRangeOffset[], glyphIdArray[]
    let c = u16::try_from(c).ok()?;
    let head = at(s, sub, 14)?;
    let segs = u64::from(be16(&head, 6) / 2);
    let ends = at(s, sub + 14, segs as usize * 2)?;
    // endCode is in increasing order: the first segment that ends at or after c
    let i = ends.as_chunks::<2>().0.iter().position(|e| u16::from_be_bytes(*e) >= c)? as u64;
    let start = be16(&at(s, sub + 16 + segs * 2 + i * 2, 2)?, 0);
    if start > c {
        return Some(false);
    }
    let delta = be16(&at(s, sub + 16 + segs * 4 + i * 2, 2)?, 0);
    let range_at = sub + 16 + segs * 6 + i * 2;
    let range = u64::from(be16(&at(s, range_at, 2)?, 0));
    let glyph = if range == 0 {
        c.wrapping_add(delta)
    } else {
        // idRangeOffset counts from its own place to the glyph in glyphIdArray
        let g = be16(&at(s, range_at + range + 2 * u64::from(c - start), 2)?, 0);
        if g == 0 {
            0
        } else {
            g.wrapping_add(delta)
        }
    };
    Some(glyph != 0)
}

/// Format 6 (one run of the Basic Multilingual Plane).
fn format6<S: Source>(s: &mut S, at: &mut At<S>, sub: u64, c: u32) -> Option<bool> {
    // format, length, language, firstCode, entryCount, glyphIdArray[entryCount]
    let head = at(s, sub, 10)?;
    let (first, count) = (u32::from(be16(&head, 6)), u32::from(be16(&head, 8)));
    if c < first || c >= first + count {
        return Some(false);
    }
    Some(be16(&at(s, sub + 10 + 2 * u64::from(c - first), 2)?, 0) != 0)
}

/// Format 12 (groups over all of Unicode): found by halving, a group of 12 bytes read at each step,
/// so a font of a hundred thousand groups is read in 17 small reads.
fn format12<S: Source>(s: &mut S, at: &mut At<S>, sub: u64, c: u32) -> Option<bool> {
    // format, reserved, length (u32), language (u32), numGroups (u32), then
    // (startCharCode, endCharCode, startGlyphID) groups in increasing order
    let head = at(s, sub, 16)?;
    let (mut lo, mut hi) = (0u64, u64::from(be32(&head, 12)));
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let g = at(s, sub + 16 + mid * 12, 12)?;
        let (first, last) = (be32(&g, 0), be32(&g, 4));
        if c < first {
            hi = mid;
        } else if c > last {
            lo = mid + 1;
        } else {
            return Some(be32(&g, 8).checked_add(c - first).is_some_and(|glyph| glyph != 0));
        }
    }
    Some(false)
}

/// From `OS/2`: whether the font says it covers Thai, and how far it is from its family's regular face.
fn style<S: Source>(s: &mut S, off: u64, len: u64) -> Option<(bool, u32, u16, bool)> {
    // usWeightClass at 4, ulUnicodeRange1 at 42 (every version), fsSelection at 62
    if len < 46 {
        return None;
    }
    let b = s.read(off, len.min(64) as usize)?;
    let thai = be32(&b, 42) & (1 << 24) != 0;
    let weight = u32::from(be16(&b, 4));
    // fsSelection's REGULAR is regular within the face's ID 1 family (Sarabun ExtraBold's says so
    // too), so the weight comes first: upright before italic (bit 0), not bold (bit 5), weight
    // nearest 400, then REGULAR (bit 6)
    let sel = if b.len() >= 64 { be16(&b, 62) } else { 0 };
    let plain = u32::from(sel & 1) * 4000 + u32::from(sel & 0x20 != 0) * 2000 + weight.abs_diff(400) * 2 + u32::from(sel & 0x40 == 0);
    // a face that says no weight (0) is regular; one that says bold in fsSelection but 400 is bold
    let w = match weight {
        0 => 400,
        w if sel & 0x20 != 0 && w < 600 => 700,
        w => w.min(1000),
    } as u16;
    Some((thai, plain, w, sel & 0x201 != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program's own folder of fonts (ใบไผ่'s Liberation, Carlito, Caladea) is found as if installed,
    /// every face of it; a folder not there, given twice, or past the bound is not kept.
    #[test]
    fn a_folder_a_program_brings_is_found_as_installed() {
        let _turn = BROUGHT_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let Some(dir) = phai_os_fonts() else { return };
        let office = dir.join("office");
        assert!(!add_folder(&office.join("no-such-folder")));
        assert!(!add_folder(&office.join("SHA256SUMS")), "a file is no folder");
        let first = add_folder(&office);
        assert!(!add_folder(&office) && !add_folder(&office.join("../office")), "the same folder once");
        assert!(first || BROUGHT.lock().unwrap().len() <= MAX_BROUGHT);
        let faces = installed_faces();
        for (family, bold, italic) in [("Liberation Sans", false, false), ("Liberation Serif", true, false), ("Liberation Mono", false, true), ("Carlito", true, true), ("Caladea", false, false)] {
            let f = find_face(&faces, family, bold, italic).unwrap_or_else(|| panic!("{family}"));
            assert_eq!((f.weight >= 600, f.italic), (bold, italic), "{family}");
        }
        assert!(find(&installed(), "carlito").is_some(), "in the font menu's list too");
        // bounded: a program that adds folders without end keeps at most MAX_BROUGHT
        for i in 0..(MAX_BROUGHT + 8) {
            let d = std::env::temp_dir().join(format!("phai-font-brought-{}-{i}", std::process::id()));
            let _ = std::fs::create_dir_all(&d);
            add_folder(&d);
            let _ = std::fs::remove_dir(&d);
        }
        assert_eq!(BROUGHT.lock().unwrap().len(), MAX_BROUGHT);
    }

    /// phai-os's fonts (read only), or None with a note when that folder is not beside this one.
    fn phai_os_fonts() -> Option<PathBuf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
        if dir.is_dir() {
            Some(dir)
        } else {
            eprintln!("skipped: {} is not here", dir.display());
            None
        }
    }

    fn temp(name: &str, bytes: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(format!("phai-bai-fonts-{}-{name}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// A font file of these tables (only the directory and the tables, which is all this reads).
    fn sfnt(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let n = tables.len();
        let mut out = Vec::new();
        out.extend_from_slice(&SFNT_1.to_be_bytes());
        out.extend_from_slice(&(n as u16).to_be_bytes());
        out.extend_from_slice(&[0; 6]);
        let mut at = 12 + 16 * n;
        for (tag, data) in tables {
            out.extend_from_slice(*tag);
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&(at as u32).to_be_bytes());
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            at += data.len().next_multiple_of(4);
        }
        for (_, data) in tables {
            out.extend_from_slice(data);
            out.resize(out.len().next_multiple_of(4), 0);
        }
        out
    }

    /// A `name` table of these records: (platform, encoding, language, name ID, string bytes).
    fn name_table(records: &[(u16, u16, u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut out = Vec::new();
        let storage = 6 + 12 * records.len();
        for v in [0, records.len() as u16, storage as u16] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        let mut at = 0usize;
        for (p, e, l, id, s) in records {
            for v in [*p, *e, *l, *id, s.len() as u16, at as u16] {
                out.extend_from_slice(&v.to_be_bytes());
            }
            at += s.len();
        }
        for (.., s) in records {
            out.extend_from_slice(s);
        }
        out
    }

    fn u16s(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect()
    }

    /// An `OS/2` table of 96 bytes with these bits in ulUnicodeRange1 and fsSelection.
    fn os2(range1: u32, selection: u16, weight: u16) -> Vec<u8> {
        let mut t = vec![0u8; 96];
        t[4..6].copy_from_slice(&weight.to_be_bytes());
        t[42..46].copy_from_slice(&range1.to_be_bytes());
        t[62..64].copy_from_slice(&selection.to_be_bytes());
        t
    }

    /// A `cmap` of these subtables: (platform, encoding, subtable).
    fn cmap(subs: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&(subs.len() as u16).to_be_bytes());
        let mut at = 4 + 8 * subs.len();
        for (p, e, t) in subs {
            out.extend_from_slice(&p.to_be_bytes());
            out.extend_from_slice(&e.to_be_bytes());
            out.extend_from_slice(&(at as u32).to_be_bytes());
            at += t.len();
        }
        for (.., t) in subs {
            out.extend_from_slice(t);
        }
        out
    }

    /// A format 4 subtable: segments (start, end, idDelta, glyphs from glyphIdArray or none),
    /// the last segment (0xFFFF) added.
    fn format4_table(segments: &[(u16, u16, u16, Option<Vec<u16>>)]) -> Vec<u8> {
        let mut segs = segments.to_vec();
        segs.push((0xFFFF, 0xFFFF, 1, None));
        let n = segs.len();
        let mut t = Vec::new();
        for v in [4u16, 0, 0, (n * 2) as u16, 0, 0, 0] {
            t.extend_from_slice(&v.to_be_bytes());
        }
        segs.iter().for_each(|s| t.extend_from_slice(&s.1.to_be_bytes()));
        t.extend_from_slice(&[0, 0]);
        segs.iter().for_each(|s| t.extend_from_slice(&s.0.to_be_bytes()));
        segs.iter().for_each(|s| t.extend_from_slice(&s.2.to_be_bytes()));
        let mut before = 0usize;
        for (i, s) in segs.iter().enumerate() {
            let r = match &s.3 {
                Some(g) => {
                    let r = (n - i) * 2 + before * 2;
                    before += g.len();
                    r
                }
                None => 0,
            };
            t.extend_from_slice(&(r as u16).to_be_bytes());
        }
        segs.iter().filter_map(|s| s.3.as_ref()).flatten().for_each(|g| t.extend_from_slice(&g.to_be_bytes()));
        t
    }

    /// A format 12 subtable of these (first, last, first glyph) groups.
    fn format12_table(groups: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut t = Vec::new();
        t.extend_from_slice(&[0, 12, 0, 0]);
        t.extend_from_slice(&((16 + 12 * groups.len()) as u32).to_be_bytes());
        t.extend_from_slice(&[0; 4]);
        t.extend_from_slice(&(groups.len() as u32).to_be_bytes());
        for g in groups {
            for v in [g.0, g.1, g.2] {
                t.extend_from_slice(&v.to_be_bytes());
            }
        }
        t
    }

    fn names_of(bytes: &[u8]) -> Vec<(String, bool)> {
        faces(&mut Bytes(bytes)).into_iter().map(|f| (f.family, f.thai)).collect()
    }

    /// Two fonts' bytes made into one TrueType Collection: each font's tables copied after the
    /// header, their offsets moved by where the font now starts (they count from the file's start).
    fn collection(fonts: &[&[u8]]) -> Vec<u8> {
        let head = (12 + 4 * fonts.len()).next_multiple_of(4);
        let mut out = vec![0u8; head];
        out[0..4].copy_from_slice(b"ttcf");
        out[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        out[8..12].copy_from_slice(&(fonts.len() as u32).to_be_bytes());
        for (i, f) in fonts.iter().enumerate() {
            let base = out.len();
            out[12 + 4 * i..16 + 4 * i].copy_from_slice(&(base as u32).to_be_bytes());
            let mut f = f.to_vec();
            for t in 0..be16(&f, 4) as usize {
                let r = 12 + 16 * t + 8;
                let moved = be32(&f, r) + base as u32;
                f[r..r + 4].copy_from_slice(&moved.to_be_bytes());
            }
            out.extend_from_slice(&f);
            out.resize(out.len().next_multiple_of(4), 0);
        }
        out
    }

    /// A small random number source (xorshift64), so the tests need no crate and repeat exactly.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    #[test]
    fn sarabun_and_noto_sans_thai_have_thai() {
        let Some(dir) = phai_os_fonts() else { return };
        for (file, family) in [
            ("google-thai/sarabun/Sarabun-Regular.ttf", "Sarabun"),
            // ID 1 is "Sarabun ExtraBold"; ID 16, the typographic family, is "Sarabun"
            ("google-thai/sarabun/Sarabun-ExtraBold.ttf", "Sarabun"),
            ("google-thai/kanit/Kanit-Italic.ttf", "Kanit"),
            ("NotoSansThai-Regular.ttf", "Noto Sans Thai"),
            ("NotoSansThai-Bold.ttf", "Noto Sans Thai"),
        ] {
            let got = read_names(&dir.join(file));
            assert_eq!(got.len(), 1, "{file}");
            assert_eq!(got[0].family, family, "{file}");
            assert!(got[0].thai, "{file} has Thai");
            assert_eq!((got[0].index, got[0].path.clone()), (0, dir.join(file)));
        }
    }

    /// A run's face: Sarabun's bold and italic faces found by the family's name, the nearest
    /// weight when asked for bold, upright when the family has no italic (Noto Sans Thai: the
    /// caller leans it), a face by its own family (name ID 1, "Sarabun Light") too.
    #[test]
    fn a_run_s_face_is_found_by_family_bold_and_italic() {
        let Some(dir) = phai_os_fonts() else { return };
        let faces = faces_under(std::slice::from_ref(&dir), MAX_FILES);
        let file = |f: Option<&FaceName>| f.map(|f| f.path.file_name().unwrap().to_string_lossy().to_string()).unwrap_or_default();
        assert_eq!(file(find_face(&faces, "Sarabun", false, false)), "Sarabun-Regular.ttf");
        assert_eq!(file(find_face(&faces, "sarabun", true, false)), "Sarabun-Bold.ttf");
        assert_eq!(file(find_face(&faces, "Sarabun", false, true)), "Sarabun-Italic.ttf");
        assert_eq!(file(find_face(&faces, "Sarabun", true, true)), "Sarabun-BoldItalic.ttf");
        assert_eq!(file(find_face(&faces, "Sarabun Light", false, false)), "Sarabun-Light.ttf");
        let noto = find_face(&faces, "Noto Sans Thai", false, true).expect("an upright face");
        assert!(!noto.italic && noto.weight == 400);
        assert_eq!(find_face(&faces, "Noto Sans Thai", true, false).map(|f| f.weight), Some(700));
        assert!(find_face(&faces, "No Such Font", false, false).is_none());
        assert!(find_face(&faces, "  ", false, false).is_none());
    }

    /// Arial Narrow and Arial Black say their typographic family is Arial (as Windows ships
    /// them): asked for Arial, the face whose own family is Arial; asked for Arial Narrow, its own.
    #[test]
    fn a_family_s_narrow_face_is_not_its_regular() {
        let face = |legacy: Option<&str>, path: &str, weight: u16| FaceName { family: "Arial".into(), legacy: legacy.map(str::to_string), path: PathBuf::from(path), index: 0, weight, italic: false };
        // sorted as installed_faces sorts them: the narrow file's name comes first
        let faces = vec![face(Some("Arial Narrow"), "ARIALN.TTF", 400), face(None, "arial.ttf", 400), face(Some("Arial Narrow"), "ARIALNB.TTF", 700), face(None, "arialbd.ttf", 700), face(Some("Arial Black"), "ariblk.ttf", 900)];
        let file = |f: Option<&FaceName>| f.map(|f| f.path.to_string_lossy().to_string()).unwrap_or_default();
        assert_eq!(file(find_face(&faces, "Arial", false, false)), "arial.ttf");
        assert_eq!(file(find_face(&faces, "Arial", true, false)), "arialbd.ttf");
        assert_eq!(file(find_face(&faces, "Arial Narrow", false, false)), "ARIALN.TTF");
        assert_eq!(file(find_face(&faces, "Arial Black", false, false)), "ariblk.ttf");
    }

    #[test]
    fn a_latin_only_font_is_not_thai() {
        let Some(dir) = phai_os_fonts() else { return };
        let got = read_names(&dir.join("IBMPlexSansThai-Latin-Regular.ttf"));
        assert_eq!(got.len(), 1);
        assert!(!got[0].family.is_empty());
        assert!(!got[0].thai, "{} says it has no Thai", got[0].family);
    }

    #[test]
    fn a_folder_gives_each_family_once_and_sorted() {
        let Some(dir) = phai_os_fonts() else { return };
        let all = scan(std::slice::from_ref(&dir), MAX_FILES);
        let keys: Vec<String> = all.iter().map(|f| f.family.to_lowercase()).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(keys, sorted, "sorted, each once");
        let sarabun: Vec<&FontName> = all.iter().filter(|f| f.family == "Sarabun").collect();
        assert_eq!(sarabun.len(), 1, "Sarabun's 16 files are one family");
        // the family's file is its regular face
        assert!(sarabun[0].path.ends_with("Sarabun-Regular.ttf"), "{}", sarabun[0].path.display());
        assert!(sarabun[0].thai);
        assert!(all.iter().any(|f| f.family == "Noto Sans Thai" && f.thai));
        // the walk reads at most as many files as it is allowed
        assert!(font_files(std::slice::from_ref(&dir), 3).len() == 3);
    }

    #[test]
    fn the_family_is_chosen_as_the_specification_says() {
        let f = |records: Vec<(u16, u16, u16, u16, Vec<u8>)>| names_of(&sfnt(&[(b"OS/2", os2(1 << 24, 0x40, 400)), (b"name", name_table(&records))]));
        // ID 16 before ID 1; Windows' US English before Thai and before the Macintosh record
        let both = f(vec![
            (1, 0, 0, 1, b"Mac One".to_vec()),
            (3, 1, 0x041E, 16, u16s("ฟอนต์ไทย")),
            (3, 1, 0x0409, 1, u16s("Family Bold")),
            (3, 1, 0x0409, 16, u16s("Family")),
        ]);
        assert_eq!(both, vec![("Family".to_string(), true)]);
        // no US English record: another Windows record
        assert_eq!(f(vec![(3, 1, 0x041E, 1, u16s("ฟอนต์ไทย"))])[0].0, "ฟอนต์ไทย");
        // an empty ID 16 falls back to ID 1
        assert_eq!(f(vec![(3, 1, 0x0409, 1, u16s("One")), (3, 1, 0x0409, 16, u16s("  "))])[0].0, "One");
        // only a Macintosh record: Mac OS Roman (0x8E is é)
        assert_eq!(f(vec![(1, 0, 0, 1, b"Caf\x8E".to_vec())])[0].0, "Café");
        // a symbol font (platform 3 encoding 0) is UTF-16 too
        assert_eq!(f(vec![(3, 0, 0x0409, 1, u16s("Symbols"))])[0].0, "Symbols");
        // an encoding this does not read is not taken for a name
        assert!(f(vec![(1, 1, 0, 1, b"\x82\xa0".to_vec())]).is_empty());
        // a long name is cut, control characters dropped
        let long = f(vec![(3, 1, 0x0409, 1, u16s(&format!("A\u{0}\u{1}{}", "x".repeat(5000))))]);
        assert_eq!(long[0].0.chars().count(), MAX_NAME_CHARS);
        assert!(long[0].0.starts_with("Ax"));
        // no OS/2: a name, no Thai
        assert_eq!(names_of(&sfnt(&[(b"name", name_table(&[(3, 1, 0x0409, 1, u16s("Plain"))]))])), vec![("Plain".to_string(), false)]);
    }

    #[test]
    fn a_collection_gives_every_font_in_it() {
        let Some(dir) = phai_os_fonts() else { return };
        let a = std::fs::read(dir.join("google-thai/sarabun/Sarabun-Regular.ttf")).unwrap();
        let b = std::fs::read(dir.join("IBMPlexSansThai-Latin-Regular.ttf")).unwrap();
        let latin = read_names(&dir.join("IBMPlexSansThai-Latin-Regular.ttf"))[0].family.clone();
        let path = temp("two.ttc", &collection(&[&a, &b]));
        let got = read_names(&path);
        let _ = std::fs::remove_file(&path);
        let got: Vec<(String, bool, u32)> = got.into_iter().map(|f| (f.family, f.thai, f.index)).collect();
        assert_eq!(got, vec![("Sarabun".to_string(), true, 0), (latin, false, 1)]);
    }

    #[test]
    fn truncated_and_broken_files_give_no_names() {
        // made here, so it runs without phai-os too
        let font = sfnt(&[(b"OS/2", os2(1 << 24, 0x40, 400)), (b"name", name_table(&[(3, 1, 0x0409, 1, u16s("Whole"))]))]);
        assert_eq!(names_of(&font).len(), 1);
        for cut in 0..font.len() {
            // every cut before the end loses part of a table the name needs (OS/2 is cut too)
            let got = names_of(&font[..cut]);
            assert!(got.is_empty() || got == vec![("Whole".to_string(), false)], "cut at {cut}: {got:?}");
        }
        assert!(names_of(&font[..font.len() - 8]).is_empty(), "the name's own bytes cut");
        // through a file as well
        let path = temp("cut.ttf", &font[..40]);
        assert!(read_names(&path).is_empty());
        let _ = std::fs::remove_file(&path);
        // tables that point past the end, a collection of four billion fonts, a .fon
        let mut far = font.clone();
        for t in 0..2 {
            far[12 + 16 * t + 8..12 + 16 * t + 16].copy_from_slice(&[0xFF; 8]);
        }
        assert!(names_of(&far).is_empty());
        assert!(names_of(b"ttcf\x00\x01\x00\x00\xFF\xFF\xFF\xFF\x00\x00\x00\x0C").is_empty());
        assert!(names_of(b"MZ\x90\x00\x03\x00\x00\x00\x04\x00\x00\x00\xFF\xFF").is_empty());
        let path = temp("dos.ttf", b"MZ\x90\x00 a .fon named .ttf");
        assert!(read_names(&path).is_empty());
        let _ = std::fs::remove_file(&path);
        assert!(read_names(Path::new("no such font.ttf")).is_empty());
        // a real font cut anywhere, when phai-os is here
        if let Some(dir) = phai_os_fonts() {
            let real = std::fs::read(dir.join("google-thai/sarabun/Sarabun-Regular.ttf")).unwrap();
            for cut in (0..real.len()).step_by(997).chain(0..600) {
                for (f, _) in names_of(&real[..cut]) {
                    assert_eq!(f, "Sarabun");
                }
            }
        }
    }

    #[test]
    fn thai_is_what_the_cmap_draws() {
        let font = |bit: bool, cmap: Option<Vec<u8>>| {
            let mut tables = vec![(b"OS/2", os2(if bit { 1 << 24 } else { 0 }, 0x40, 400)), (b"name", name_table(&[(3, 1, 0x0409, 1, u16s("T"))]))];
            if let Some(c) = cmap {
                tables.push((b"cmap", c));
            }
            names_of(&sfnt(&tables))[0].1
        };
        let latin = (0x20, 0x7E, 0xFFE3, None);
        // the bit set for the baht sign alone (as Carlito and Cascadia Code do): not Thai
        assert!(!font(true, Some(cmap(&[(3, 1, format4_table(&[latin.clone(), (0x0E3F, 0x0E3F, 0xF1C4, None)]))]))));
        // the Thai letters there: Thai, by format 4's idDelta and by its glyphIdArray
        assert!(font(true, Some(cmap(&[(3, 1, format4_table(&[latin.clone(), (0x0E01, 0x0E3A, 0xF300, None)]))]))));
        assert!(font(false, Some(cmap(&[(3, 1, format4_table(&[(0x0E00, 0x0E02, 0, Some(vec![0, 7, 8]))]))]))), "no bit, but ก is drawn");
        assert!(!font(true, Some(cmap(&[(3, 1, format4_table(&[(0x0E00, 0x0E02, 0, Some(vec![5, 0, 8]))]))]))), "ก's glyph is 0");
        // format 12, before format 4 and among many groups
        let many: Vec<(u32, u32, u32)> = (0..5000u32).map(|i| (0x10000 + i * 4, 0x10000 + i * 4 + 1, 100 + i)).collect();
        let mut with_thai = vec![(0x20, 0x7E, 1), (0x0E01, 0x0E3A, 200)];
        with_thai.extend(&many);
        assert!(font(false, Some(cmap(&[(3, 1, format4_table(std::slice::from_ref(&latin))), (3, 10, format12_table(&with_thai))]))));
        let mut without = vec![(0x20, 0x7E, 1), (0x0E3F, 0x0E3F, 200)];
        without.extend(&many);
        assert!(!font(true, Some(cmap(&[(3, 10, format12_table(&without))]))));
        // format 6
        let mut f6 = vec![0, 6, 0, 0, 0, 0, 0x0E, 0x00, 0, 3];
        f6.extend_from_slice(&[0, 0, 0, 9, 0, 0]);
        assert!(font(false, Some(cmap(&[(0, 3, f6)]))));
        // no cmap, or none this reads (Macintosh format 0), or a broken one: the bit decides
        assert!(font(true, None));
        assert!(!font(false, None));
        let mac0: Vec<u8> = [0u8, 0, 1, 6, 0, 0].into_iter().chain([1u8; 256]).collect();
        assert!(font(true, Some(cmap(&[(1, 0, mac0)]))));
        assert!(font(true, Some(cmap(&[(3, 1, vec![0, 4, 0xFF])]))));
        let mut far = cmap(&[(3, 1, format4_table(&[latin]))]);
        far[8..12].copy_from_slice(&[0x7F, 0xFF, 0xFF, 0xFF]);
        assert!(font(true, Some(far)));
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let seed = sfnt(&[
            (b"OS/2", os2(1 << 24, 0x40, 400)),
            (b"name", name_table(&[(3, 1, 0x0409, 1, u16s("Seed")), (1, 0, 0, 16, b"Seed".to_vec())])),
            (b"cmap", cmap(&[(3, 1, format4_table(&[(0x0E00, 0x0E02, 0, Some(vec![5, 6, 7]))])), (3, 10, format12_table(&[(0x20, 0x7E, 1), (0x0E01, 0x0E3A, 200)]))])),
        ]);
        for round in 0..20_000 {
            let mut b: Vec<u8> = match round % 4 {
                // the seed font with a few bytes changed: offsets, counts, lengths go wild
                0 | 1 => {
                    let mut b = seed.clone();
                    for _ in 0..1 + rng.next() % 6 {
                        let at = (rng.next() as usize) % b.len();
                        b[at] = rng.next() as u8;
                    }
                    b
                }
                _ => (0..rng.next() % 300).map(|_| rng.next() as u8).collect(),
            };
            // random bytes behind each kind of beginning
            if round % 4 == 3 && b.len() >= 4 {
                let tags: [&[u8; 4]; 4] = [b"ttcf", b"OTTO", b"true", b"\x00\x01\x00\x00"];
                b[..4].copy_from_slice(tags[(rng.next() % 4) as usize]);
            }
            for (name, _) in names_of(&b) {
                assert!(!name.is_empty() && name.chars().count() <= MAX_NAME_CHARS);
            }
        }
    }

    /// Tests that add a folder of fonts ([`add_folder`], for the whole process) and those that read
    /// [`installed`] twice and compare take turns: run side by side, the folder came between the two
    /// reads (installed_on_this_machine failed so, 2026-12-11).
    static BROUGHT_TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(windows)]
    #[test]
    fn installed_on_this_machine() {
        let _turn = BROUGHT_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let t = std::time::Instant::now();
        let all = installed();
        let first = t.elapsed();
        let t = std::time::Instant::now();
        let again = installed();
        let second = t.elapsed();
        eprintln!("installed(): {} families, {} with Thai; {first:?} the first time, {second:?} the second", all.len(), all.iter().filter(|f| f.thai).count());
        assert!(!all.is_empty());
        assert_eq!(all, again);
        let keys: Vec<String> = all.iter().map(|f| f.family.to_lowercase()).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(keys, sorted, "sorted, each family once");
        assert!(all.iter().all(|f| f.path.is_file()));
        // the fonts that set the Thai bit for ฿ alone are not Thai; Windows' own Thai fonts are
        for (family, thai) in [("Carlito", false), ("Cascadia Code", false), ("Leelawadee UI", true), ("Tahoma", true), ("Segoe UI", false)] {
            if let Some(f) = all.iter().find(|f| f.family == family) {
                assert_eq!(f.thai, thai, "{family}");
            }
        }
        if std::env::var_os("PHAI_FONTS_LIST").is_some() {
            for f in &all {
                eprintln!("{}{} [{}#{}]", f.family, if f.thai { " (ไทย)" } else { "" }, f.path.display(), f.index);
            }
        }
    }
}
