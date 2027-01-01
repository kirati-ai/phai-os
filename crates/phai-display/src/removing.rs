//! ถอนโปรแกรม, from ตั้งค่าไผ่ > โปรแกรม > โปรแกรมที่ติดตั้ง and the dock (the owner, 2026-12-29: "มีจุด 3 จุดให้คลิก หรือ คลิกขวา uninstall คลิกแล้ว remove
//! เลย เอาออกให้หมด"): every program but the system's. What is the machine's, phaid takes off (`program-remove`); what is the
//! person's own (a Windows program's box, a program in their own folder, and the settings and cache the program left in their home)
//! goes by their own right. What they made with it (documents, pictures, songs, playlists) is never touched.

use phai_sys::own;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The menu's words.
pub const WORDS: &str = "ถอนโปรแกรม";

/// Whether `cmd` may be taken off: a Windows program, an installed Linux one, or one of Phai's that is no part of the system.
pub fn may_go(cmd: &str) -> bool {
    cmd.starts_with("phai-win run ") || own::removable(cmd).is_some() || cmd.strip_prefix(crate::installed::CMD).is_some_and(|id| !id.is_empty())
}

/// The entry of `cmd` in the person's own folder, when that is where it is.
pub fn own_entry(home: &Path, cmd: &str) -> Option<PathBuf> {
    let id = cmd.strip_prefix(crate::installed::CMD).filter(|i| !i.is_empty() && !i.contains('/'))?;
    let f = home.join(".local/share/applications").join(format!("{id}.desktop"));
    f.symlink_metadata().is_ok().then_some(f)
}

/// The size on the disk of Phai's program `file`, all its files; a folder's is counted once and kept until the program changes.
pub fn size(file: &'static str) -> u64 {
    type Kept = HashMap<&'static str, (Option<std::time::SystemTime>, u64)>;
    static KEPT: std::sync::Mutex<Option<Kept>> = std::sync::Mutex::new(None);
    fn of(p: &Path) -> u64 {
        match p.symlink_metadata() {
            Ok(m) if m.is_dir() => std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| of(&e.path())).sum(),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        }
    }
    let changed = std::fs::metadata(format!("/usr/local/bin/{file}")).and_then(|m| m.modified()).ok();
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(HashMap::new);
    if let Some((_, n)) = kept.get(file).filter(|(t, _)| *t == changed) {
        return *n;
    }
    let n = own::files_of(file).iter().map(|p| of(Path::new(p))).sum();
    kept.insert(file, (changed, n));
    n
}

/// phaid asked to take `cmd` off; the Thai of a refusal.
#[cfg(unix)]
fn ask(cmd: &str) -> Result<(), String> {
    let args = vec![("program".into(), phai_json::Value::from(cmd))];
    phai_ipc::call_with("program-remove", args, Some(std::time::Duration::from_secs(600))).map(|_| ()).map_err(|e| phai_sys::words::said(&e.to_string()).to_string())
}

#[cfg(not(unix))]
fn ask(_: &str) -> Result<(), String> {
    Err("ใช้ได้บนระบบปฏิบัติการไผ่เท่านั้น".into())
}

/// The names a program's folders in a home may have: what its menu calls it, its program's file, its package.
fn names(cmd: &str, package: Option<&str>) -> Vec<String> {
    let first = cmd.strip_prefix(crate::installed::CMD).unwrap_or(cmd).split_whitespace().next().unwrap_or("");
    let mut v = vec![first.to_string()];
    // org.mozilla.firefox-esr: its last part too
    if let Some((_, last)) = first.rsplit_once('.') {
        v.push(last.into());
    }
    v.extend(own::removable(cmd).map(String::from));
    v.extend(package.map(String::from));
    v.retain(|n| !n.is_empty());
    v
}

/// Takes `cmd` off, on a thread: `windows` is phai-win, `families` phai-universal and `delete` `rm -rf --`, all as the person. The Thai of what went wrong.
pub fn work(cmd: &str, home: &Path, windows: &mut Command, families: &mut Command, delete: &mut Command) -> Result<(), String> {
    if let Some(id) = cmd.strip_prefix("phai-win run ") {
        return match windows.args(["remove", id]).status() {
            Ok(s) if s.success() => Ok(()),
            _ => Err("ลองอีกครั้ง".into()),
        };
    }
    // of another family: ป่าไผ่ knows all that is its
    if let Some(p) = crate::installed::find(cmd).filter(|p| !p.family.is_empty() && own_entry(home, cmd).is_some()) {
        return match families.args(["--th", "remove", &p.family]).output() {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("phai-universal: ").chars().take(200).collect()),
            Err(_) => Err("ลองอีกครั้ง".into()),
        };
    }
    let mut package = None;
    let mut paths: Vec<PathBuf> = Vec::new();
    match own_entry(home, cmd) {
        Some(entry) => {
            // a program of the person's own folder: its file there goes with it
            let exe = crate::installed::find(cmd).and_then(|p| p.argv.first().map(PathBuf::from)).filter(|e| e.starts_with(home) && !e.components().any(|c| c.as_os_str() == ".."));
            paths.extend(exe);
            paths.push(entry);
        }
        None => {
            let id = cmd.strip_prefix(crate::installed::CMD).unwrap_or("");
            let db = phai_sys::packages::parse_installed(&std::fs::read_to_string("/lib/apk/db/installed").unwrap_or_default());
            package = phai_sys::packages::owner(&db, &format!("/usr/share/applications/{id}.desktop")).map(|p| p.name.clone());
            // a large one's files take a while to go on an old disk
            ask(cmd)?;
        }
    }
    let mut names = names(cmd, package.as_deref());
    // LibreOffice's programs share one folder: it goes with the last of them
    if package.is_some_and(|p| p.starts_with("libreoffice")) && !Path::new("/usr/bin/libreoffice").exists() {
        names.push("libreoffice".into());
    }
    let list = |d: &str| std::fs::read_dir(home.join(d)).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    paths.extend(own::leftovers(&names, list).into_iter().map(|p| home.join(p)));
    if !paths.is_empty() && !delete.args(&paths).status().is_ok_and(|s| s.success()) {
        return Err("ลบไฟล์ที่เหลือในบ้านไม่หมด".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_program_but_the_systems() {
        for c in ["phai-win run a", "app firefox-esr", "app phai-studio", "phai-calc", "phai-music", "phai-player", "phai-view", "phai-notes", "phai-help", "phai-keys", "admin-keys"] {
            assert!(may_go(c), "{c}");
        }
        for c in ["programs", "settings", "phai-files", "users", "phai-center", "foot", "admin-terminal", "lock", "logout", "setup", "about", "screenshot", "record", "server-manager", "phai-roles net", "app "] {
            assert!(!may_go(c), "{c}");
        }
    }

    #[test]
    fn the_names_its_folders_may_have() {
        assert_eq!(names("app org.mozilla.firefox-esr", Some("firefox-esr")), ["org.mozilla.firefox-esr", "firefox-esr", "firefox-esr"]);
        assert_eq!(names("admin-keys", None), ["admin-keys", "phai-keys"]);
        assert!(names("", None).is_empty());
    }
}
