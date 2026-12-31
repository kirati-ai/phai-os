//! `program-remove` (docs/ipc.md): a program taken off the machine, asked from ตั้งค่าไผ่ > โปรแกรม > โปรแกรมที่ติดตั้ง (the owner,
//! 2026-12-29: "คลิกแล้ว remove เลย เอาออกให้หมด", "ต้องทำให้ remove ได้หมดทุกโปรแกรม ไม่มีข้อจำกัดใดๆ ยกเว้น system โปรแกรม").
//!
//! Three kinds, by what put them there:
//! - one of Phai's (phai-sys `own::REMOVABLE`): its files deleted, its name written in /etc/phai/removed first, so a power
//!   cut in the middle or an update that brings it again ends the same way (`again`, at each start);
//! - a package's: `apk del`, and what only it needed with it. Asked of apk first without doing it: when a part of the
//!   system would go too, it is refused and nothing is changed;
//! - one put in /usr/local or /opt by its own installer: its entry, its program, its folder in /opt.
//!
//! A person's own files are never touched from here (this runs as root): what the program left in a home is
//! taken away by phai-display as that person. Its processes left behind (a helper with no window) are ended.
//! One at a time.

#![cfg_attr(not(unix), allow(dead_code))]

use phai_ipc::{Code, Fault, Request};
use phai_json::Value;
use phai_sys::own;
use std::path::{Path, PathBuf};

/// Packages the machine does not work without: a removal that would take one is refused.
const SYSTEM: [&str; 24] = [
    "alpine-base", "alpine-baselayout", "apk-tools", "busybox", "musl", "openrc", "dbus", "foot", "pipewire", "wireplumber", "wireless-regdb", "iwd", "dhcpcd", "e2fsprogs",
    "dosfstools", "openssl", "tzdata", "ca-certificates-bundle", "linux-lts", "mkinitfs", "grub-efi", "alsa-ucm-conf", "font-noto-thai", "fontconfig",
];

/// Why it was not done: the English for logs, the Thai for people (as `net-set` says it).
fn refused(en: &str, th: &str) -> Fault {
    Fault::new(Code::Failed, format!("refused ({en}) | {th}"))
}

/// What a program is made of.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    Own(&'static str),
    Packages(Vec<String>),
    Placed(Vec<PathBuf>),
}

/// An entry's id as a file name: letters, digits and `. _ - + @`, never a path.
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && !id.starts_with(['.', '-']) && id.chars().all(|c| c.is_ascii_alphanumeric() || "._-+@".contains(c))
}

/// How `program` (what the desktop's lists call it) goes. `entry(id)`: its desktop entry in the machine's folders, `packages`: apk's.
fn plan(program: &str, entry: impl Fn(&str) -> Option<(PathBuf, String)>, packages: &[phai_sys::packages::Package]) -> Result<Plan, Fault> {
    if let Some(f) = own::removable(program) {
        return Ok(Plan::Own(f));
    }
    let id = program.strip_prefix("app ").filter(|i| id_ok(i)).ok_or_else(|| refused("a part of the system", "โปรแกรมนี้เป็นของระบบ ถอนไม่ได้"))?;
    let (file, text) = entry(id).ok_or_else(|| refused("not on this machine", "ไม่พบโปรแกรมนี้ในเครื่องแล้ว"))?;
    if let Some(p) = phai_sys::packages::owner(packages, &file.to_string_lossy()) {
        let mut names = vec![p.name.clone()];
        // the last of LibreOffice's programs takes what they all shared, and what was asked for beside them (its words, its look)
        let office = ["writer", "calc", "impress", "draw", "base", "math"].map(|n| format!("libreoffice-{n}"));
        if office.contains(&p.name) && !packages.iter().any(|o| o.name != p.name && office.contains(&o.name)) {
            names.extend(packages.iter().filter(|o| o.name.starts_with("libreoffice-") && o.name != p.name).map(|o| o.name.clone()));
        }
        return Ok(Plan::Packages(names));
    }
    // the program its entry starts, only in the folders programs are put in by hand
    let exec = text.lines().find_map(|l| l.strip_prefix("Exec=")).unwrap_or("").trim_start();
    let exe = match exec.strip_prefix('"') {
        Some(q) => q.split('"').next().unwrap_or(""),
        None => exec.split_whitespace().next().unwrap_or(""),
    };
    let mut paths = vec![file];
    paths.extend(placed(exe));
    Ok(Plan::Placed(paths))
}

/// What goes with the program file `exe`: its own folder in /opt, or the file in /usr/local/bin (never one of Phai's, which has its
/// own way); nothing for a program elsewhere.
fn placed(exe: &str) -> Option<PathBuf> {
    if exe.split('/').any(|p| p == "..") {
        return None;
    }
    if let Some(name) = exe.strip_prefix("/opt/").and_then(|r| r.split_once('/')).map(|(n, _)| n).filter(|n| id_ok(n)) {
        return Some(PathBuf::from(format!("/opt/{name}")));
    }
    let name = exe.strip_prefix("/usr/local/bin/")?;
    (id_ok(name) && !name.starts_with("phai") && !["phs", "cargo"].contains(&name)).then(|| PathBuf::from(exe))
}

/// The packages `apk del --simulate` says would go: its `Purging NAME (VERSION)` lines.
fn purged(said: &str) -> Vec<&str> {
    said.lines().filter_map(|l| l.split_once("Purging ")?.1.split_whitespace().next()).collect()
}

/// The part of the system that would go with a removal, if any.
fn system_in<'a>(said: &'a str) -> Option<&'a str> {
    purged(said).into_iter().find(|p| SYSTEM.contains(p))
}

pub fn command(req: &Request) -> Result<Value, Fault> {
    let program = req.args.iter().find(|(n, _)| n == "program").and_then(|(_, v)| v.as_str()).unwrap_or("");
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    work(program)
}

/// `path` deleted, a folder with all in it, a link never followed. Already gone is done.
fn delete(path: &Path) -> std::io::Result<()> {
    let gone = |r: std::io::Result<()>| match r {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    };
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => gone(std::fs::remove_dir_all(path)),
        Ok(_) => gone(std::fs::remove_file(path)),
        Err(e) => gone(Err(e)),
    }
}

/// The files of Phai's program `file` deleted under `root`; the first that cannot be is said.
fn delete_own(root: &Path, file: &str) -> std::io::Result<()> {
    let mut first = Ok(());
    for p in own::files_of(file) {
        let r = delete(&root.join(p.trim_start_matches('/')));
        if first.is_ok() {
            first = r;
        }
    }
    first
}

/// `file` written in /etc/phai/removed under `root`, safe on the disk before anything is deleted.
fn note(root: &Path, file: &str) -> std::io::Result<()> {
    use std::io::Write;
    let at = root.join(own::REMOVED.trim_start_matches('/'));
    let mut text = std::fs::read_to_string(&at).unwrap_or_default();
    if own::removed(&text).contains(&file) {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(file);
    text.push('\n');
    let new = at.with_extension("new");
    let mut f = std::fs::File::create(&new)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&new, &at)
}

/// The programs /etc/phai/removed names that are here again (an update brought them, or the power was cut in the middle).
fn again_in(root: &Path) -> Vec<&'static str> {
    let text = std::fs::read_to_string(root.join(own::REMOVED.trim_start_matches('/'))).unwrap_or_default();
    own::removed(&text).into_iter().filter(|f| own::files_of(f).iter().any(|p| root.join(p.trim_start_matches('/')).symlink_metadata().is_ok())).collect()
}

/// At each start: those taken off again.
pub fn again() {
    for f in again_in(Path::new("/")) {
        match delete_own(Path::new("/"), f) {
            Ok(()) => eprintln!("phaid: {f} was taken off by a person: taken off again"),
            Err(e) => eprintln!("phaid: {f}, taken off by a person, is here again and could not be deleted: {e}"),
        }
    }
}

/// The processes whose program file is one of `files` or in one of those folders.
fn running(files: &[PathBuf]) -> Vec<i32> {
    let me = std::process::id() as i32;
    let of = |e: std::fs::DirEntry| {
        let pid: i32 = e.file_name().to_str()?.parse().ok()?;
        let exe = std::fs::read_link(e.path().join("exe")).ok()?;
        (pid > 1 && pid != me && files.iter().any(|f| exe.starts_with(f))).then_some(pid)
    };
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(of).collect()
}

#[cfg(unix)]
fn work(program: &str) -> Result<Value, Fault> {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let packages = phai_sys::packages::parse_installed(&std::fs::read_to_string("/lib/apk/db/installed").unwrap_or_default());
    let entry = |id: &str| {
        ["/usr/local/share/applications", "/usr/share/applications"].iter().find_map(|d| {
            let f = Path::new(d).join(format!("{id}.desktop"));
            let m = std::fs::metadata(&f).ok().filter(|m| m.is_file() && m.len() <= 64 * 1024)?;
            let _ = m;
            Some((f.clone(), std::fs::read_to_string(&f).ok()?))
        })
    };
    let failed = |e: String| {
        eprintln!("phaid: {program} not taken off: {e}");
        refused(&e, "ถอนไม่สำเร็จ ลองอีกครั้ง หรือเปิดเครื่องใหม่แล้วลอง")
    };
    let plan = plan(program, entry, &packages)?;
    let files: Vec<PathBuf> = match &plan {
        Plan::Own(f) => own::files_of(f).into_iter().map(PathBuf::from).collect(),
        Plan::Placed(p) => p.clone(),
        Plan::Packages(names) => packages.iter().filter(|p| names.contains(&p.name)).flat_map(|p| p.files.iter().map(|f| Path::new("/").join(f))).collect(),
    };
    let left = running(&files);
    match &plan {
        Plan::Own(f) => {
            note(Path::new("/"), f).map_err(|e| failed(format!("{}: {e}", own::REMOVED)))?;
            delete_own(Path::new("/"), f).map_err(|e| failed(e.to_string()))?;
        }
        Plan::Placed(paths) => {
            // the entry last: while it is there the program is still listed, and can be taken off again
            for p in paths.iter().rev() {
                delete(p).map_err(|e| failed(format!("{}: {e}", p.display())))?;
            }
        }
        Plan::Packages(names) => {
            let base = ["del", "--no-progress", "--rdepends", "--no-network", "--repositories-file", "/dev/null"];
            let run = |more: &[&str]| std::process::Command::new("apk").args(base).args(more).args(names).stdin(std::process::Stdio::null()).output();
            let said = run(&["--simulate"]).map_err(|e| failed(format!("apk: {e}")))?;
            let words = String::from_utf8_lossy(&said.stdout).into_owned();
            if let Some(p) = system_in(&words) {
                return Err(refused(&format!("{p} would go with it"), "ระบบใช้โปรแกรมนี้อยู่ ถอนไม่ได้"));
            }
            if !said.status.success() {
                return Err(failed(format!("apk: {}", String::from_utf8_lossy(&said.stderr).trim())));
            }
            let done = run(&[]).map_err(|e| failed(format!("apk: {e}")))?;
            // apk may end well and leave the package (something else still needs it): what is on the machine is what counts
            let now = phai_sys::packages::parse_installed(&std::fs::read_to_string("/lib/apk/db/installed").unwrap_or_default());
            if now.iter().any(|p| p.name == names[0]) {
                return Err(failed(format!("apk ended with {}: {} {}", done.status, String::from_utf8_lossy(&done.stdout).trim(), String::from_utf8_lossy(&done.stderr).trim())));
            }
        }
    }
    for pid in left {
        // SAFETY: kill(2) with a pid above 1 whose program file was the one just taken off.
        unsafe { kill(pid, 15) };
    }
    eprintln!("phaid: {program} taken off");
    Ok(Value::object([("program", Value::from(program)), ("removed", Value::from(true))]))
}

#[cfg(not(unix))]
fn work(_: &str) -> Result<Value, Fault> {
    Err(refused("Linux only", "ใช้ได้บนระบบปฏิบัติการไผ่เท่านั้น"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_sys::packages::Package;

    fn package(name: &str, files: &[&str]) -> Package {
        Package { name: name.into(), files: files.iter().map(|f| f.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn how_each_kind_goes() {
        let db = [
            package("firefox-esr", &["usr/share/applications/org.mozilla.firefox-esr.desktop", "usr/lib/firefox-esr/firefox-esr"]),
            package("libreoffice-calc", &["usr/share/applications/libreoffice-calc.desktop"]),
            package("libreoffice-writer", &["usr/share/applications/libreoffice-writer.desktop"]),
            package("libreoffice-lang-th", &[]),
        ];
        let entry = |id: &str| {
            let exec = match id {
                "game" => "\"/opt/game/bin/game\" %U",
                "tool" => "/usr/local/bin/tool --window",
                "sly" => "/opt/../etc/shadow",
                "bin" => "/bin/sh -c x",
                "ours" => "/usr/local/bin/phaid",
                "org.mozilla.firefox-esr" | "libreoffice-calc" => "/usr/bin/x",
                _ => return None,
            };
            Some((PathBuf::from(format!("/usr/share/applications/{id}.desktop")), format!("[Desktop Entry]\nExec={exec}\n")))
        };
        assert_eq!(plan("phai-calc", entry, &db).unwrap(), Plan::Own("phai-calc"));
        assert_eq!(plan("app phai-studio", entry, &db).unwrap(), Plan::Own("phai-studio"));
        assert_eq!(plan("app org.mozilla.firefox-esr", entry, &db).unwrap(), Plan::Packages(vec!["firefox-esr".into()]));
        assert_eq!(plan("app libreoffice-calc", entry, &db).unwrap(), Plan::Packages(vec!["libreoffice-calc".into()]), "Writer is still here");
        let last = [db[1].clone(), db[3].clone()];
        assert_eq!(plan("app libreoffice-calc", entry, &last).unwrap(), Plan::Packages(vec!["libreoffice-calc".into(), "libreoffice-lang-th".into()]));
        let placed = |id: &str| match plan(&format!("app {id}"), entry, &db).unwrap() {
            Plan::Placed(p) => p[1..].iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            p => panic!("{p:?}"),
        };
        assert_eq!(placed("game"), ["/opt/game"]);
        assert_eq!(placed("tool"), ["/usr/local/bin/tool"]);
        for only_its_entry in ["sly", "bin", "ours"] {
            assert!(placed(only_its_entry).is_empty(), "{only_its_entry}");
        }
        for system in ["", "settings", "foot", "phai-files", "phai-center", "phaid", "app ", "app ../../etc/passwd", "app -x", "app .hidden", "app a/b", "/bin/sh", "phai-win run x"] {
            assert!(plan(system, entry, &db).is_err(), "{system:?}");
        }
        assert!(plan("app gone", entry, &db).is_err());
    }

    #[test]
    fn a_part_of_the_system_never_goes_with_a_program() {
        let said = "WARNING: x\n(1/3) Purging firefox-esr (153.8.0-r0)\n( 2/3) Purging libevent (2.1.13-r0)\nOK: 1 MiB\n";
        assert_eq!(purged(said), ["firefox-esr", "libevent"]);
        assert_eq!(system_in(said), None);
        assert_eq!(system_in("(1/2) Purging a (1)\n(2/2) Purging pipewire (1.6)\n"), Some("pipewire"));
    }

    /// Taken off, written down first; brought again by an update, taken off again; only its own files go.
    #[test]
    fn one_of_phais_goes_and_stays_gone() {
        let root = std::env::temp_dir().join(format!("phai-remove-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let put = |p: &str| {
            let p = root.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        };
        for p in ["usr/local/bin/phai-studio", "usr/local/bin/phai-calc", "opt/phai-studio/a/b", "usr/share/applications/phai-studio.desktop"] {
            put(p);
        }
        std::fs::create_dir_all(root.join("etc/phai")).unwrap();
        for _ in 0..2 {
            note(&root, "phai-studio").unwrap();
            assert_eq!(again_in(&root), ["phai-studio"], "the power cut here: found at the next start");
            delete_own(&root, "phai-studio").unwrap();
            assert!(!root.join("opt/phai-studio").exists() && !root.join("usr/local/bin/phai-studio").exists() && !root.join("usr/share/applications/phai-studio.desktop").exists());
            assert!(root.join("usr/local/bin/phai-calc").exists() && again_in(&root).is_empty());
            put("usr/local/bin/phai-studio");
            put("opt/phai-studio/new");
        }
        note(&root, "phai-calc").unwrap();
        assert_eq!(std::fs::read_to_string(root.join("etc/phai/removed")).unwrap(), "phai-studio\nphai-calc\n");
        let _ = std::fs::remove_dir_all(&root);
    }
}
