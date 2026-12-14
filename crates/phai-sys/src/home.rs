//! A person's home (docs/people-files.md, ฟ1; the owner, 2026-12-14: "แสดงให้เห็นในการจัดหมวดหมู่ เหมือนๆ
//! windows เลย", "แต่ปัญหาหลัก คือไฟล์ ของแต่ละ user นี่สิ"): theirs alone (0700, as Windows' C:\Users\NAME),
//! with seven folders by kind. On the disk the folders keep the names every Linux program knows
//! (freedesktop's xdg-user-dirs: Desktop, Documents...), written in ~/.config/user-dirs.dirs; Phai
//! shows their Thai names ([`thai_name`]), as Windows' Explorer shows "เอกสาร" for Documents.
//!
//! What if...
//! - the home is older and already has the Thai folders (เอกสาร, made by hand or by an earlier Phai):
//!   those are used and named in user-dirs.dirs, no second folder is made beside them;
//! - user-dirs.dirs is there already (the person or a program wrote it): it is kept as it is, and only
//!   the folders it names that are missing are made;
//! - it names a folder outside the home, or the home itself (XDG_DESKTOP_DIR="$HOME/"): left alone;
//! - something in the way is a link (someone pointed ~/Documents at /etc): never followed, never
//!   given to the person, never made private; a link as the home itself: nothing is done;
//! - a file stands where a folder should be: left alone (Phai does not delete a person's file);
//! - the home is not the person's (a home shared by hand, /root): not made private, nothing made;
//! - it runs at every login: what is there stays, so the second time does nothing;
//! - the home has an ACL (folders opened to the people of the machine, crate::share): its mask, the
//!   mode's group bits, is kept; "other" is still made nothing.

use std::path::{Path, PathBuf};

/// The folders: user-dirs.dirs' key, the name on the disk, the Thai name Phai shows; in the order
/// ไฟล์ไผ่ lists them, as Windows' Explorer does.
pub const FOLDERS: [(&str, &str, &str); 7] = [
    ("XDG_DESKTOP_DIR", "Desktop", "เดสก์ท็อป"),
    ("XDG_DOWNLOAD_DIR", "Downloads", "ดาวน์โหลด"),
    ("XDG_DOCUMENTS_DIR", "Documents", "เอกสาร"),
    ("XDG_PICTURES_DIR", "Pictures", "รูปภาพ"),
    ("XDG_MUSIC_DIR", "Music", "เพลง"),
    ("XDG_VIDEOS_DIR", "Videos", "วิดีโอ"),
    ("XDG_PUBLICSHARE_DIR", "Public", "สาธารณะ"),
];

/// Where user-dirs.dirs is in a home.
pub fn dirs_file(home: &Path) -> PathBuf {
    home.join(".config/user-dirs.dirs")
}

/// The folders named in a user-dirs.dirs text: (key, path), `$HOME` as `home`, those outside the
/// home or the home itself left out.
pub fn parse_dirs(text: &str, home: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = Vec::new();
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with('#') {
            continue;
        }
        let Some((k, val)) = l.split_once('=') else { continue };
        let val = val.trim().trim_matches('"');
        let p = match val.strip_prefix("$HOME") {
            Some(rest) => home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(val),
        };
        let inside = p.starts_with(home) && p != home && !p.components().any(|c| matches!(c, std::path::Component::ParentDir));
        if inside && !v.iter().any(|(key, _)| key == k.trim()) {
            v.push((k.trim().to_string(), p));
        }
    }
    v
}

/// The folder of `key` in `home` as it is to be: user-dirs.dirs' (`named`), else a Thai folder
/// already there (`thai_there`), else the name on the disk.
fn choose(home: &Path, key: &str, named: &[(String, PathBuf)], thai_there: &dyn Fn(&Path) -> bool) -> PathBuf {
    let (_, disk, thai) = FOLDERS.iter().find(|f| f.0 == key).copied().unwrap_or((key, key, key));
    if let Some((_, p)) = named.iter().find(|(k, _)| k == key) {
        return p.clone();
    }
    let t = home.join(thai);
    if thai_there(&t) {
        t
    } else {
        home.join(disk)
    }
}

/// The folder of kind `key` (one of [`FOLDERS`]) in `home`, as user-dirs.dirs names it.
pub fn folder(home: &Path, key: &str) -> PathBuf {
    let named = parse_dirs(&std::fs::read_to_string(dirs_file(home)).unwrap_or_default(), home);
    choose(home, key, &named, &|p| p.is_dir())
}

/// The seven folders of `home` as they are named now (user-dirs.dirs read once): where each is,
/// its key and its Thai name; those that are not there are in the list too (the caller looks).
pub fn folders_of(home: &Path) -> Vec<(PathBuf, &'static str, &'static str)> {
    let named = parse_dirs(&std::fs::read_to_string(dirs_file(home)).unwrap_or_default(), home);
    FOLDERS.iter().map(|(k, _, thai)| (choose(home, k, &named, &|p| p.is_dir()), *k, *thai)).collect()
}

/// user-dirs.dirs' text for these folders.
pub fn dirs_text(home: &Path, folders: &[(&str, PathBuf)]) -> String {
    let mut t = String::from("# The folders of this home by kind (xdg-user-dirs), written by Phai; Phai shows them in Thai\n");
    for (k, p) in folders {
        let rel = p.strip_prefix(home).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
        t.push_str(&format!("{k}=\"$HOME/{rel}\"\n"));
    }
    t
}

/// The Thai name Phai shows for `path` when it is one of the folders of kind of `home` (by
/// user-dirs.dirs, or by its name on the disk at the top of the home); None for any other.
pub fn thai_name(home: &Path, path: &Path) -> Option<&'static str> {
    if path.parent() != Some(home) {
        return None;
    }
    let named = parse_dirs(&std::fs::read_to_string(dirs_file(home)).unwrap_or_default(), home);
    FOLDERS.iter().find(|(k, disk, _)| named.iter().any(|(nk, p)| nk == k && p == path) || path.file_name().is_some_and(|n| n == *disk)).map(|f| f.2)
}

/// What [`make`] did, in words for a log.
#[derive(Debug, Default, PartialEq)]
pub struct Made {
    pub private: bool,
    pub folders: Vec<String>,
    pub dirs_file: bool,
}

/// Makes `home` the person's (`uid`, `gid`): private (0700), its seven folders there, and
/// user-dirs.dirs written if it was not. Run as root (at login, by phai-display); what is there
/// stays. Errors are only for the home itself; a folder that cannot be made is left out.
#[cfg(unix)]
pub fn make(home: &Path, uid: u32, gid: u32) -> std::io::Result<Made> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let meta = std::fs::symlink_metadata(home)?;
    if !meta.is_dir() || meta.uid() != uid {
        return Err(std::io::Error::other(format!("{} is not this person's folder", home.display())));
    }
    let mut made = Made::default();
    // private: nothing for "other"; the group bits only as an ACL's mask (the person opened a
    // folder to the people of the machine, crate::share: the home lets that group pass, and a
    // chmod to 0700 would set the mask to nothing and close every way)
    let acl = crate::acl::get(home, crate::acl::ACCESS).ok().flatten().is_some_and(|e| e.iter().any(|x| x.tag == crate::acl::MASK));
    let want = if acl { 0o700 | (meta.mode() & 0o070) } else { 0o700 };
    if meta.mode() & 0o777 != want {
        std::fs::set_permissions(home, std::fs::Permissions::from_mode(want))?;
        made.private = true;
    }
    let plain_dir = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let mine = |p: &Path, mode: u32| {
        let _ = std::os::unix::fs::lchown(p, Some(uid), Some(gid));
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
    };
    let file = dirs_file(home);
    let had = std::fs::symlink_metadata(&file).ok();
    let named = match &had {
        Some(m) if m.is_file() => parse_dirs(&std::fs::read_to_string(&file).unwrap_or_default(), home),
        _ => Vec::new(),
    };
    let chosen: Vec<(&str, PathBuf)> = FOLDERS.iter().map(|(k, _, _)| (*k, choose(home, k, &named, &plain_dir))).collect();
    for (_, p) in &chosen {
        // only a folder straight in the home, or under one already there that is not a link
        let parent_ok = p.parent().is_some_and(|d| d == home || plain_dir(d));
        if !parent_ok || std::fs::symlink_metadata(p).is_ok() {
            continue;
        }
        if std::fs::create_dir(p).is_ok() {
            mine(p, 0o755);
            made.folders.push(p.strip_prefix(home).unwrap_or(p).to_string_lossy().into_owned());
        }
    }
    if had.is_none() {
        let config = home.join(".config");
        if std::fs::symlink_metadata(&config).is_err() && std::fs::create_dir(&config).is_ok() {
            mine(&config, 0o700);
        }
        if plain_dir(&config) && std::fs::write(&file, dirs_text(home, &chosen)).is_ok() {
            mine(&file, 0o644);
            made.dirs_file = true;
        }
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_dirs_read_and_written() {
        let h = Path::new("/home/somjai");
        let t = "# a comment\nXDG_DOCUMENTS_DIR=\"$HOME/งาน\"\nXDG_DESKTOP_DIR=\"$HOME/\"\nXDG_MUSIC_DIR=\"/etc\"\nXDG_VIDEOS_DIR=\"$HOME/../x\"\nXDG_DOCUMENTS_DIR=\"$HOME/later\"\n";
        assert_eq!(parse_dirs(t, h), vec![("XDG_DOCUMENTS_DIR".to_string(), h.join("งาน"))], "outside the home, the home itself and .. left out; the first wins");
        let folders: Vec<(&str, PathBuf)> = FOLDERS.iter().map(|(k, d, _)| (*k, h.join(d))).collect();
        let text = dirs_text(h, &folders);
        let back = parse_dirs(&text, h);
        assert_eq!(back.len(), 7);
        assert_eq!(back[2], ("XDG_DOCUMENTS_DIR".to_string(), h.join("Documents")));
        // a Thai folder already there is taken; user-dirs.dirs' wins over both
        let none: &dyn Fn(&Path) -> bool = &|_| false;
        let thai: &dyn Fn(&Path) -> bool = &|p| p.ends_with("เอกสาร");
        assert_eq!(choose(h, "XDG_DOCUMENTS_DIR", &[], none), h.join("Documents"));
        assert_eq!(choose(h, "XDG_DOCUMENTS_DIR", &[], thai), h.join("เอกสาร"));
        assert_eq!(choose(h, "XDG_DOCUMENTS_DIR", &parse_dirs(t, h), thai), h.join("งาน"));
    }

    #[test]
    fn thai_names_only_at_the_top_of_the_home() {
        let h = Path::new("/nowhere/home/somjai");
        assert_eq!(thai_name(h, &h.join("Documents")), Some("เอกสาร"));
        assert_eq!(thai_name(h, &h.join("Public")), Some("สาธารณะ"));
        assert_eq!(thai_name(h, &h.join("Documents/Pictures")), None, "deeper down, the name as it is");
        assert_eq!(thai_name(h, &h.join("งาน")), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_home_made_private_with_its_folders() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let base = std::env::temp_dir().join(format!("phai-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("somjai");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (uid, gid) = { let m = std::fs::metadata(&home).unwrap(); (m.uid(), m.gid()) };
        // an older home: its Thai เอกสาร, a link where รูปภาพ's folder goes, a file where Music goes
        std::fs::create_dir(home.join("เอกสาร")).unwrap();
        std::os::unix::fs::symlink("/etc", home.join("Pictures")).unwrap();
        std::fs::write(home.join("Music"), b"a person's file").unwrap();
        let m = make(&home, uid, gid).unwrap();
        assert!(m.private && m.dirs_file);
        assert_eq!(std::fs::metadata(&home).unwrap().mode() & 0o777, 0o700);
        assert_eq!(m.folders, ["Desktop", "Downloads", "Videos", "Public"], "เอกสาร kept, the link and the file left alone");
        assert!(std::fs::symlink_metadata(home.join("Pictures")).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(home.join("Music")).unwrap(), b"a person's file");
        assert_eq!(folder(&home, "XDG_DOCUMENTS_DIR"), home.join("เอกสาร"));
        assert_eq!(thai_name(&home, &home.join("เอกสาร")), Some("เอกสาร"));
        // the second login: nothing more
        assert_eq!(make(&home, uid, gid).unwrap(), Made::default());
        // not this person's home, or a link as the home: nothing
        assert!(make(&home, uid + 1, gid).is_err());
        std::os::unix::fs::symlink(&home, base.join("link")).unwrap();
        assert!(make(&base.join("link"), uid, gid).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
