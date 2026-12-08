//! The shares' files as SMB sees them (docs/smb.md ส3): a name from the client turned into a
//! path inside the share, never outside it ([`resolve`]); Windows' wildcards ([`matches`]); what a
//! file is, in MS-FSCC's information classes ([`Info`], [`file_info`], [`dir_entry`],
//! [`fs_info`]). No socket and no session here, so it is all tested on any machine.

use crate::wire::status;
use std::path::{Path, PathBuf};

/// A share: its name as clients type it, and its folder on the Server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareDef {
    pub name: String,
    pub dir: PathBuf,
    /// What the share list says of it (the directory's display name).
    pub remark: String,
}

/// What a person may do in a share, as the directory says (the kernel holds every folder's own
/// rights again, through POSIX ACLs, as the person: docs/directory.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    None,
    Read,
    Write,
}

/// File attributes (MS-FSCC 2.6).
pub mod attr {
    pub const READONLY: u32 = 0x01;
    pub const HIDDEN: u32 = 0x02;
    pub const DIRECTORY: u32 = 0x10;
    pub const ARCHIVE: u32 = 0x20;
}

/// The letters a name may not hold (MS-FSCC 2.1.5.2), and those that would leave the share.
fn bad_part(p: &str) -> bool {
    p.is_empty() || p == "." || p == ".." || p.len() > 255 || p.chars().any(|c| (c as u32) < 0x20 || matches!(c, '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

/// A name in UTF-16LE (as SMB carries it) as text; None if it is not UTF-16.
pub fn utf16_text(b: &[u8]) -> Option<String> {
    if b.len() % 2 != 0 {
        return None;
    }
    String::from_utf16(&b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).ok()
}

pub fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// The parts of a name inside a share (`a\b\c`, a leading `\` allowed): each one checked, so no
/// name leaves the share (`..`), names a stream (`file:stream`) or holds a wildcard.
pub fn parts(name: &str) -> Result<Vec<&str>, u32> {
    let name = name.strip_prefix('\\').unwrap_or(name);
    if name.is_empty() {
        return Ok(vec![]);
    }
    let ps: Vec<&str> = name.split('\\').collect();
    if ps.len() > 256 || ps.iter().any(|p| bad_part(p)) {
        return Err(status::OBJECT_NAME_INVALID);
    }
    Ok(ps)
}

/// `part` in the folder `dir`: as written, or else the one whose name differs only in case
/// (Windows does not care about case; Linux does). A link is never followed: it is as if it
/// were not there, so nothing leads out of the share.
fn find(dir: &Path, part: &str) -> Result<Option<PathBuf>, u32> {
    let exact = dir.join(part);
    match std::fs::symlink_metadata(&exact) {
        Ok(m) => return Ok((!m.file_type().is_symlink()).then_some(exact)),
        // a folder the person may not go into: refused, not "not there" (Windows says so too)
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Err(status::ACCESS_DENIED),
        Err(_) => {}
    }
    let want = part.to_lowercase();
    // one pass over the folder, only when the exact name is not there; a folder that may be
    // gone into but not listed (a drop box) finds exact names only
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(None) };
    Ok(rd.flatten().find(|e| e.file_name().to_str().is_some_and(|n| n.to_lowercase() == want)).filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink())).map(|e| e.path()))
}

/// A name inside the share at `root` as a path: every folder on the way must be there (else
/// OBJECT_PATH_NOT_FOUND); the last part may not be (the bool says whether it is).
pub fn resolve(root: &Path, name: &str) -> Result<(PathBuf, bool), u32> {
    let ps = parts(name)?;
    let mut at = root.to_path_buf();
    for (i, p) in ps.iter().enumerate() {
        let last = i + 1 == ps.len();
        match find(&at, p)? {
            Some(q) if last => return Ok((q, true)),
            Some(q) if q.is_dir() => at = q,
            Some(_) => return Err(status::OBJECT_PATH_NOT_FOUND),
            None if last => return Ok((at.join(p), false)),
            None => return Err(status::OBJECT_PATH_NOT_FOUND),
        }
    }
    Ok((at, true))
}

/// Windows' wildcards (MS-FSCC 2.1.4.4), case not minded: `*` any run, `?` one letter, and the
/// DOS forms `<` (as `*`), `>` (as `?`) and `"` (as `.`). Linear in the name's length times the
/// pattern's (a backtracking point at the last `*` only).
pub fn matches(pattern: &str, name: &str) -> bool {
    if pattern == "*" || pattern.is_empty() {
        return true;
    }
    let p: Vec<char> = pattern.to_lowercase().chars().map(|c| match c {
        '<' => '*',
        '>' => '?',
        '"' => '.',
        c => c,
    }).collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

/// What a file is, as SMB says it: times in Windows' count, sizes, attributes, an id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Info {
    pub created: u64,
    pub accessed: u64,
    pub written: u64,
    pub changed: u64,
    pub size: u64,
    pub alloc: u64,
    pub attrs: u32,
    pub id: u64,
    pub links: u32,
}

fn ft(t: std::io::Result<std::time::SystemTime>) -> u64 {
    t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| crate::filetime(d.as_secs(), d.subsec_nanos())).unwrap_or(0)
}

impl Info {
    /// From the file's metadata; `name` for the hidden mark (a name starting with a dot).
    pub fn of(m: &std::fs::Metadata, name: &str) -> Info {
        let written = ft(m.modified());
        let mut attrs = if m.is_dir() { attr::DIRECTORY } else { attr::ARCHIVE };
        if name.starts_with('.') && name != "." && name != ".." {
            attrs |= attr::HIDDEN;
        }
        if m.permissions().readonly() {
            attrs |= attr::READONLY;
        }
        let size = if m.is_dir() { 0 } else { m.len() };
        #[cfg(unix)]
        let (changed, id, links, alloc) = {
            use std::os::unix::fs::MetadataExt;
            (crate::filetime(m.ctime().max(0) as u64, m.ctime_nsec().clamp(0, 999_999_999) as u32), m.ino(), m.nlink().min(u32::MAX as u64) as u32, m.blocks() * 512)
        };
        #[cfg(not(unix))]
        let (changed, id, links, alloc) = (written, 0, 1, size.div_ceil(4096) * 4096);
        // a file system that keeps no birth time: the last write, as the earliest known
        let born = ft(m.created());
        Info { created: if born == 0 { written } else { born }, accessed: ft(m.accessed()), written, changed, size, alloc, attrs, id, links }
    }

    pub fn is_dir(&self) -> bool {
        self.attrs & attr::DIRECTORY != 0
    }

    /// The four times, as 32 bytes.
    fn times(&self, b: &mut Vec<u8>) {
        for t in [self.created, self.accessed, self.written, self.changed] {
            b.extend_from_slice(&t.to_le_bytes());
        }
    }
}

/// File information classes (MS-FSCC 2.4).
pub mod class {
    pub const DIRECTORY: u8 = 0x01;
    pub const FULL_DIRECTORY: u8 = 0x02;
    pub const BOTH_DIRECTORY: u8 = 0x03;
    pub const BASIC: u8 = 0x04;
    pub const STANDARD: u8 = 0x05;
    pub const INTERNAL: u8 = 0x06;
    pub const EA: u8 = 0x07;
    pub const ACCESS: u8 = 0x08;
    pub const NAME: u8 = 0x09;
    pub const RENAME: u8 = 0x0a;
    pub const NAMES: u8 = 0x0c;
    pub const DISPOSITION: u8 = 0x0d;
    pub const POSITION: u8 = 0x0e;
    pub const MODE: u8 = 0x10;
    pub const ALIGNMENT: u8 = 0x11;
    pub const ALL: u8 = 0x12;
    pub const ALLOCATION: u8 = 0x13;
    pub const END_OF_FILE: u8 = 0x14;
    pub const STREAM: u8 = 0x16;
    pub const NETWORK_OPEN: u8 = 0x22;
    pub const ATTRIBUTE_TAG: u8 = 0x23;
    pub const ID_BOTH_DIRECTORY: u8 = 0x25;
    pub const ID_FULL_DIRECTORY: u8 = 0x26;
    pub const DISPOSITION_EX: u8 = 0x40;
}

/// A file information class for QUERY_INFO (MS-FSCC 2.4); `name` is the file's name from the
/// share's root (for FileNameInformation), `access` the open's granted access.
pub fn file_info(cls: u8, i: &Info, name: &str, access: u32, delete_pending: bool) -> Option<Vec<u8>> {
    let mut b = Vec::with_capacity(104);
    let basic = |b: &mut Vec<u8>| {
        i.times(b);
        b.extend_from_slice(&i.attrs.to_le_bytes());
        b.extend_from_slice(&[0; 4]);
    };
    let standard = |b: &mut Vec<u8>| {
        b.extend_from_slice(&i.alloc.to_le_bytes());
        b.extend_from_slice(&i.size.to_le_bytes());
        b.extend_from_slice(&i.links.max(1).to_le_bytes());
        b.push(delete_pending as u8);
        b.push(i.is_dir() as u8);
        b.extend_from_slice(&[0; 2]);
    };
    let named = |b: &mut Vec<u8>| {
        let n = utf16(&format!("\\{}", name.trim_start_matches('\\')));
        b.extend_from_slice(&(n.len() as u32).to_le_bytes());
        b.extend_from_slice(&n);
    };
    match cls {
        class::BASIC => basic(&mut b),
        class::STANDARD => standard(&mut b),
        class::INTERNAL => b.extend_from_slice(&i.id.to_le_bytes()),
        class::EA => b.extend_from_slice(&0u32.to_le_bytes()),
        class::ACCESS => b.extend_from_slice(&access.to_le_bytes()),
        class::NAME => named(&mut b),
        class::POSITION => b.extend_from_slice(&0u64.to_le_bytes()),
        class::MODE => b.extend_from_slice(&0u32.to_le_bytes()),
        class::ALIGNMENT => b.extend_from_slice(&0u32.to_le_bytes()),
        class::ALL => {
            basic(&mut b);
            standard(&mut b);
            b.extend_from_slice(&i.id.to_le_bytes());
            b.extend_from_slice(&0u32.to_le_bytes()); // EA
            b.extend_from_slice(&access.to_le_bytes());
            b.extend_from_slice(&0u64.to_le_bytes()); // position
            b.extend_from_slice(&0u32.to_le_bytes()); // mode
            b.extend_from_slice(&0u32.to_le_bytes()); // alignment
            named(&mut b);
        }
        class::NETWORK_OPEN => {
            i.times(&mut b);
            b.extend_from_slice(&i.alloc.to_le_bytes());
            b.extend_from_slice(&i.size.to_le_bytes());
            b.extend_from_slice(&i.attrs.to_le_bytes());
            b.extend_from_slice(&[0; 4]);
        }
        class::ATTRIBUTE_TAG => {
            b.extend_from_slice(&i.attrs.to_le_bytes());
            b.extend_from_slice(&0u32.to_le_bytes());
        }
        // a file's one stream, ::$DATA; a folder has none
        class::STREAM => {
            if !i.is_dir() {
                let n = utf16("::$DATA");
                b.extend_from_slice(&0u32.to_le_bytes());
                b.extend_from_slice(&(n.len() as u32).to_le_bytes());
                b.extend_from_slice(&i.size.to_le_bytes());
                b.extend_from_slice(&i.alloc.to_le_bytes());
                b.extend_from_slice(&n);
            }
        }
        _ => return None,
    }
    Some(b)
}

/// One entry of a folder's listing in class `cls` (MS-FSCC 2.4.8, 2.4.10, 2.4.14, 2.4.17,
/// 2.4.18, 2.4.28), its NextEntryOffset left 0 for the caller.
pub fn dir_entry(cls: u8, i: &Info, name: &str) -> Option<Vec<u8>> {
    let n = utf16(name);
    let mut b = Vec::with_capacity(104 + n.len());
    b.extend_from_slice(&0u32.to_le_bytes()); // NextEntryOffset
    b.extend_from_slice(&0u32.to_le_bytes()); // FileIndex
    if cls == class::NAMES {
        b.extend_from_slice(&(n.len() as u32).to_le_bytes());
        b.extend_from_slice(&n);
        return Some(b);
    }
    i.times(&mut b);
    b.extend_from_slice(&i.size.to_le_bytes());
    b.extend_from_slice(&i.alloc.to_le_bytes());
    b.extend_from_slice(&i.attrs.to_le_bytes());
    b.extend_from_slice(&(n.len() as u32).to_le_bytes());
    match cls {
        class::DIRECTORY => {}
        class::FULL_DIRECTORY => b.extend_from_slice(&0u32.to_le_bytes()),
        class::ID_FULL_DIRECTORY => {
            b.extend_from_slice(&0u32.to_le_bytes()); // EaSize
            b.extend_from_slice(&0u32.to_le_bytes()); // Reserved
            b.extend_from_slice(&i.id.to_le_bytes());
        }
        class::BOTH_DIRECTORY | class::ID_BOTH_DIRECTORY => {
            b.extend_from_slice(&0u32.to_le_bytes()); // EaSize
            b.push(0); // no short (8.3) name
            b.push(0);
            b.extend_from_slice(&[0; 24]);
            if cls == class::ID_BOTH_DIRECTORY {
                b.extend_from_slice(&[0; 2]);
                b.extend_from_slice(&i.id.to_le_bytes());
            }
        }
        _ => return None,
    }
    b.extend_from_slice(&n);
    Some(b)
}

/// File system information classes (MS-FSCC 2.5) for a share: `total` and `free` bytes, its
/// `label`, `serial`, `created`.
pub fn fs_info(cls: u8, total: u64, free: u64, label: &str, serial: u32, created: u64) -> Option<Vec<u8>> {
    const UNIT: u64 = 4096;
    let mut b = Vec::new();
    match cls {
        // FileFsVolumeInformation
        1 => {
            let l = utf16(label);
            b.extend_from_slice(&created.to_le_bytes());
            b.extend_from_slice(&serial.to_le_bytes());
            b.extend_from_slice(&(l.len() as u32).to_le_bytes());
            b.extend_from_slice(&[0, 0]);
            b.extend_from_slice(&l);
        }
        // FileFsSizeInformation: allocation units of 8 sectors of 512 bytes
        3 => {
            b.extend_from_slice(&(total / UNIT).to_le_bytes());
            b.extend_from_slice(&(free / UNIT).to_le_bytes());
            b.extend_from_slice(&8u32.to_le_bytes());
            b.extend_from_slice(&512u32.to_le_bytes());
        }
        // FileFsDeviceInformation: a disk
        4 => {
            b.extend_from_slice(&7u32.to_le_bytes());
            b.extend_from_slice(&0u32.to_le_bytes());
        }
        // FileFsAttributeInformation: case kept, Unicode names, 255 letters, "NTFS" as Windows
        // programs expect of a share they save to
        5 => {
            let n = utf16("NTFS");
            b.extend_from_slice(&(0x02u32 | 0x04).to_le_bytes());
            b.extend_from_slice(&255u32.to_le_bytes());
            b.extend_from_slice(&(n.len() as u32).to_le_bytes());
            b.extend_from_slice(&n);
        }
        // FileFsFullSizeInformation
        7 => {
            b.extend_from_slice(&(total / UNIT).to_le_bytes());
            b.extend_from_slice(&(free / UNIT).to_le_bytes());
            b.extend_from_slice(&(free / UNIT).to_le_bytes());
            b.extend_from_slice(&8u32.to_le_bytes());
            b.extend_from_slice(&512u32.to_le_bytes());
        }
        // FileFsSectorSizeInformation: 512-byte sectors, aligned
        11 => {
            for v in [512u32, 512, 512, 512, 0x3, 0, 0] {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
        _ => return None,
    }
    Some(b)
}

/// The folder's size and free space, in bytes.
#[cfg(target_os = "linux")]
pub fn space(dir: &Path) -> (u64, u64) {
    #[repr(C)]
    struct StatVfs {
        bsize: u64,
        frsize: u64,
        blocks: u64,
        bfree: u64,
        bavail: u64,
        files: u64,
        ffree: u64,
        favail: u64,
        fsid: u64,
        flag: u64,
        namemax: u64,
        spare: [i32; 6],
    }
    extern "C" {
        fn statvfs(path: *const std::os::raw::c_char, buf: *mut StatVfs) -> i32;
    }
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return (0, 0) };
    let mut s = std::mem::MaybeUninit::<StatVfs>::zeroed();
    // SAFETY: statvfs(3) on a NUL-ended path, into a buffer of its size (musl's struct statvfs on 64-bit)
    if unsafe { statvfs(c.as_ptr(), s.as_mut_ptr()) } != 0 {
        return (0, 0);
    }
    // SAFETY: filled by statvfs above
    let s = unsafe { s.assume_init() };
    (s.blocks * s.frsize, s.bavail * s.frsize)
}

#[cfg(not(target_os = "linux"))]
pub fn space(_dir: &Path) -> (u64, u64) {
    (1 << 40, 1 << 39)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_the_share() {
        assert_eq!(parts("").unwrap(), Vec::<&str>::new());
        assert_eq!(parts("\\").unwrap(), Vec::<&str>::new());
        assert_eq!(parts("ปี 2569\\รายงาน.txt").unwrap(), vec!["ปี 2569", "รายงาน.txt"]);
        for bad in ["..", "a\\..\\b", "a\\.", "a:stream", "a/b", "a\\\\b", "a\u{0}b", "*.txt", "a\\", "x\u{1f}"] {
            assert_eq!(parts(bad), Err(status::OBJECT_NAME_INVALID), "{bad:?}");
        }
        assert_eq!(utf16_text(&utf16("ไผ่")).as_deref(), Some("ไผ่"));
        assert_eq!(utf16_text(&[0x00, 0xd8]), None, "a lone surrogate");
        assert_eq!(utf16_text(&[1]), None);
    }

    #[test]
    fn found_whatever_the_case() {
        let root = std::env::temp_dir().join(format!("phai-smb-share-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Docs").join("ปี 2569")).unwrap();
        std::fs::write(root.join("Docs").join("report.docx"), b"x").unwrap();
        let (p, there) = resolve(&root, "docs\\REPORT.DOCX").unwrap();
        assert!(there && p.to_string_lossy().to_lowercase().ends_with("report.docx"), "{p:?}");
        let (p, there) = resolve(&root, "DOCS\\new.txt").unwrap();
        assert!(!there && p.ends_with("new.txt"));
        // Linux minds case: the names as they are on the disk
        #[cfg(unix)]
        {
            assert!(resolve(&root, "docs\\REPORT.DOCX").unwrap().0.ends_with("Docs/report.docx"));
            assert_eq!(p, root.join("Docs").join("new.txt"));
        }
        assert_eq!(resolve(&root, "nope\\x.txt"), Err(status::OBJECT_PATH_NOT_FOUND));
        assert_eq!(resolve(&root, "Docs\\report.docx\\x"), Err(status::OBJECT_PATH_NOT_FOUND), "a file is no folder");
        assert_eq!(resolve(&root, "").unwrap(), (root.clone(), true));
        assert!(resolve(&root, "docs\\ปี 2569").unwrap().0.ends_with("ปี 2569"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", root.join("out")).unwrap();
            assert_eq!(resolve(&root, "out\\passwd"), Err(status::OBJECT_PATH_NOT_FOUND), "a link is never followed");
            assert!(!resolve(&root, "out").unwrap().1);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn windows_wildcards() {
        assert!(matches("*", "anything"));
        assert!(matches("*.TXT", "รายงาน.txt"));
        assert!(!matches("*.txt", "a.docx"));
        assert!(matches("a?c", "abc") && !matches("a?c", "abbc"));
        assert!(matches("<.doc\"", "x.doc.") && matches("rep*rt*", "report.final"));
        assert!(matches("desktop.ini", "Desktop.ini"));
        assert!(!matches("a*b*c", &"a".repeat(2000)), "no blow-up on a long name");
    }

    #[test]
    fn information_classes_have_their_sizes() {
        let i = Info { created: 1, accessed: 2, written: 3, changed: 4, size: 10, alloc: 4096, attrs: attr::ARCHIVE, id: 77, links: 1 };
        // MS-FSCC: Basic 40, Standard 24, Internal 8, NetworkOpen 56, AttributeTag 8
        assert_eq!(file_info(class::BASIC, &i, "a", 0, false).unwrap().len(), 40);
        assert_eq!(file_info(class::STANDARD, &i, "a", 0, false).unwrap().len(), 24);
        assert_eq!(file_info(class::INTERNAL, &i, "a", 0, false).unwrap(), 77u64.to_le_bytes());
        assert_eq!(file_info(class::NETWORK_OPEN, &i, "a", 0, false).unwrap().len(), 56);
        assert_eq!(file_info(class::ATTRIBUTE_TAG, &i, "a", 0, false).unwrap().len(), 8);
        // All: 40 + 24 + 8 + 4 + 4 + 8 + 4 + 4 + 4 + the name "\a" (4 bytes)
        assert_eq!(file_info(class::ALL, &i, "a", 0, false).unwrap().len(), 100 + 4);
        assert_eq!(file_info(class::STREAM, &i, "a", 0, false).unwrap().len(), 24 + 14);
        assert_eq!(file_info(0x30, &i, "a", 0, false), None);
        // listings: the name starts at 64, 68, 94, 104, 80, 12
        for (cls, at) in [(class::DIRECTORY, 64), (class::FULL_DIRECTORY, 68), (class::BOTH_DIRECTORY, 94), (class::ID_BOTH_DIRECTORY, 104), (class::ID_FULL_DIRECTORY, 80), (class::NAMES, 12)] {
            let e = dir_entry(cls, &i, "ไผ่").unwrap();
            assert_eq!(e.len(), at + 6, "class {cls:#x}");
            assert_eq!(&e[at..], &utf16("ไผ่")[..]);
        }
        assert_eq!(&dir_entry(class::ID_BOTH_DIRECTORY, &i, "x").unwrap()[96..104], &77u64.to_le_bytes());
        // file systems: Size 24, Device 8, FullSize 32, SectorSize 28
        assert_eq!(fs_info(3, 1 << 30, 1 << 29, "", 0, 0).unwrap().len(), 24);
        assert_eq!(fs_info(4, 0, 0, "", 0, 0).unwrap().len(), 8);
        assert_eq!(fs_info(7, 1 << 30, 1 << 29, "", 0, 0).unwrap().len(), 32);
        assert_eq!(fs_info(11, 0, 0, "", 0, 0).unwrap().len(), 28);
        assert_eq!(fs_info(1, 0, 0, "docs", 5, 0).unwrap().len(), 18 + 8);
    }
}
