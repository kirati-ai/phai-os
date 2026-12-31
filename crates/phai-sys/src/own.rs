//! Phai's own programs on a machine: the files each is made of, and which of them a person may take off
//! (the owner, 2026-12-29: "ต้องทำให้ remove ได้หมดทุกโปรแกรม ไม่มีข้อจำกัดใดๆ ยกเว้น system โปรแกรม"). Read by ศูนย์โปรแกรม (their
//! sizes), ตั้งค่าไผ่'s โปรแกรมที่ติดตั้ง (what may go) and phaid (which takes them off).

/// What the roles install (phai-install's lists, the same files): a program's files are found in them.
pub const LISTS: [&str; 3] = [include_str!("../../../roles/common.list"), include_str!("../../../roles/server.list"), include_str!("../../../roles/desktop.list")];

/// Files a program has that its name does not say: (program, paths).
const MORE_FILES: [(&str, &[&str]); 7] = [
    ("phai-sound", &["/usr/share/sounds/phai"]),
    // the family's programs that no list names since 2026-12-23: where their own installers put them
    ("cargo", &["/usr/local/share/phai-crates", "/usr/share/phai"]),
    ("phai-studio", &["/opt/phai-studio", "/usr/share/applications/phai-studio.desktop", "/usr/share/icons/hicolor/256x256/apps/phai-studio.png"]),
    ("phs", &["/usr/local/share/phs"]),
    ("phai-win", &["/usr/share/applications/phai-exe.desktop"]),
    ("phai-dbstudio", &["/usr/share/applications/phai-dbstudio.desktop", "/usr/share/icons/hicolor/256x256/apps/phai-dbstudio.png"]),
    ("phai-desk", &["/usr/bin/phai-desk-agent", "/usr/share/applications/phai-desk.desktop", "/usr/share/icons/hicolor/256x256/apps/phai-desk.png"]),
];

/// Every path the roles install for the program `file`: its own (the file, folder, desktop entry, icon,
/// licences: a last part named as the program, before any `.`), not under /etc (settings are the machine's),
/// and those [`MORE_FILES`] names. `phai`, the command, is its file alone (/usr/share/phai is cargo's).
pub fn files_of(file: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in LISTS.iter().flat_map(|t| t.lines()).map(str::trim).filter(|l| l.starts_with('/') && !l.starts_with("/etc/")) {
        let last = l.rsplit('/').next().unwrap_or("");
        let stem = last.split('.').next().unwrap_or("");
        let own = if file == "phai" { l == "/usr/local/bin/phai" } else { stem == file };
        if own && !v.iter().any(|p| p == l) {
            v.push(l.to_string());
        }
    }
    for (p, more) in MORE_FILES {
        if p == file {
            v.extend(more.iter().map(|m| m.to_string()));
        }
    }
    let bin = format!("/usr/local/bin/{file}");
    if !v.contains(&bin) {
        v.push(bin);
    }
    v
}

/// The programs a person may take off, by their file. Every other one is the system's: the screen and its settings, files,
/// the users, updates, the terminal a machine is mended with, and what a Server's services are run from.
pub const REMOVABLE: [&str; 12] = ["phai-notes", "phai-view", "phai-music", "phai-player", "phai-calc", "phai-font-manager", "phai-help", "phai-keys", "phai-studio", "phai-dbstudio", "phai-desk", "phai-browser"];

/// Where the programs taken off are written down, one file name a line: an update that brings one again has it
/// taken off again, until its line is gone.
pub const REMOVED: &str = "/etc/phai/removed";

/// The program's file of what a menu starts (`phai-calc`, `app phai-studio`, `admin-keys`), when it is one of Phai's that may be
/// taken off.
pub fn removable(cmd: &str) -> Option<&'static str> {
    let first = cmd.strip_prefix("app ").unwrap_or(cmd).split_whitespace().next()?;
    let file = if first == "admin-keys" { "phai-keys" } else { first };
    REMOVABLE.iter().find(|f| **f == file).copied()
}

/// The programs [`REMOVED`]'s text names, only those that may be taken off (a line of anything else is nothing).
pub fn removed(text: &str) -> Vec<&'static str> {
    REMOVABLE.iter().filter(|f| text.lines().any(|l| l.trim() == **f)).copied().collect()
}

/// Folders a program keeps its settings, its cache and its state in, under a home, by the names it has (`names`: its file, its
/// entry's id, its package), as paths from that home. `listed(dir)` gives the names in a folder of the home. What a person made is never among
/// them: only `.cache`, `.config`, `.local/share` and `.local/state`, and in those only what carries the program's own name.
pub fn leftovers(names: &[&str], listed: impl Fn(&str) -> Vec<String>) -> Vec<String> {
    let mut v = Vec::new();
    let named = |n: &str| names.iter().any(|m| m.len() > 1 && n.eq_ignore_ascii_case(m));
    for d in [".cache", ".config", ".local/share", ".local/state"] {
        v.extend(listed(d).into_iter().filter(|n| named(n)).map(|n| format!("{d}/{n}")));
    }
    // programs whose folder has another name than theirs
    const OTHER: [(&str, &[&str]); 5] = [
        ("firefox-esr", &[".mozilla/firefox", ".cache/mozilla/firefox", ".config/mozilla/firefox", ".config/mozilla/firefox-esr"]),
        ("firefox", &[".mozilla/firefox", ".cache/mozilla/firefox", ".config/mozilla/firefox"]),
        ("phai-music", &[".cache/phai/music-library.tsv", ".config/phai/music.conf"]),
        ("phai-player", &[".config/phai/video.conf", ".config/phai/video-resume.tsv"]),
        // when the last of its programs goes
        ("libreoffice", &[".config/libreoffice", ".cache/libreoffice"]),
    ];
    for (n, paths) in OTHER {
        if named(n) {
            for p in paths {
                let (dir, name) = p.rsplit_once('/').unwrap_or(("", p));
                if !v.iter().any(|x| x == p) && listed(dir).iter().any(|x| x == name) {
                    v.push(p.to_string());
                }
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_may_be_taken_off() {
        for (cmd, file) in [("phai-calc", "phai-calc"), ("app phai-studio", "phai-studio"), ("admin-keys", "phai-keys"), ("phai-keys", "phai-keys")] {
            assert_eq!(removable(cmd), Some(file), "{cmd}");
        }
        for system in ["", "programs", "settings", "phai-files", "users", "phai-center", "foot", "admin-terminal", "phai-roles net", "phaid", "phai-display", "app firefox-esr", "app ", "phai-calc/..", "../phai-calc"] {
            assert_eq!(removable(system), None, "{system:?}");
        }
        // each has its files, all of them in the folders programs are put in
        for f in REMOVABLE {
            let files = files_of(f);
            assert!(files.contains(&format!("/usr/local/bin/{f}")), "{f}: {files:?}");
            assert!(files.iter().all(|p| ["/usr/local/bin/", "/usr/bin/phai-desk-agent", "/usr/share/", "/opt/"].iter().any(|d| p.starts_with(d)) && !p.contains("..") && p.len() > 8), "{f}: {files:?}");
        }
    }

    #[test]
    fn what_was_taken_off_is_read_back() {
        assert_eq!(removed("phai-music\n phai-calc \nphaid\n/etc\n\n../x\nphai-calc\n"), ["phai-music", "phai-calc"]);
        assert!(removed("").is_empty());
    }

    #[test]
    fn a_programs_own_folders_only() {
        let home = |d: &str| -> Vec<String> {
            let v: &[&str] = match d {
                ".cache" => &["mozilla", "phai", "mesa_shader_cache", "MPV"],
                ".cache/mozilla" => &["firefox", "other"],
                ".cache/phai" => &["music-library.tsv"],
                ".config" => &["phai", "mozilla", "libreoffice", "mpv", "gtk-3.0"],
                ".config/mozilla" => &["firefox", "firefox-esr"],
                ".config/phai" => &["look", "music.conf", "music-playlists", "video.conf"],
                _ => &[],
            };
            v.iter().map(|s| s.to_string()).collect()
        };
        assert_eq!(leftovers(&["firefox-esr", "org.mozilla.firefox-esr"], home), [".cache/mozilla/firefox", ".config/mozilla/firefox", ".config/mozilla/firefox-esr"]);
        // the playlists a person made stay
        assert_eq!(leftovers(&["phai-music"], home), [".cache/phai/music-library.tsv", ".config/phai/music.conf"]);
        assert_eq!(leftovers(&["mpv"], home), [".cache/MPV", ".config/mpv"]);
        assert_eq!(leftovers(&["libreoffice-calc"], home), Vec::<String>::new(), "Writer still uses them");
        for none in [&[][..], &[""][..], &["."][..], &["phai-calc"][..]] {
            assert!(leftovers(none, home).is_empty(), "{none:?}");
        }
    }
}
