//! The wall around a box (docs/blueprint.md 2.9, "ความปลอดภัย": one program, one box; it sees its
//! own box and the person's folders, not the system's files to change nor another program's box;
//! walled by the kernel, not by Wine).
//!
//! The kernel's part is Landlock (Documentation/userspace-api/landlock.rst of the Linux kernel):
//! a list of what may be done beneath which paths; everything else is refused, for the program
//! and all it starts. This file is the list, as plain data, so it is tested anywhere; `main.rs`
//! hands it to the kernel.

/// What may be done beneath a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Read files and list folders.
    Read,
    /// Read, and run programs and libraries.
    ReadRun,
    /// Everything: read, write, make, remove, rename, run.
    All,
}

/// One rule: a path and what may be done beneath it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub path: String,
    pub access: Access,
}

/// The system's folders a Windows program needs and may read (Wine, its libraries, fonts, the
/// settings in /etc), and run programs from.
pub const SYSTEM_RUN: [&str; 5] = ["/usr", "/lib", "/bin", "/sbin", "/opt"];
pub const SYSTEM_READ: [&str; 4] = ["/etc", "/var/cache", "/proc", "/sys"];
/// Where any program may write: devices (sound, the graphics card), the temporary folders,
/// flash drives.
pub const SHARED_WRITE: [&str; 5] = ["/dev", "/tmp", "/var/tmp", "/media", "/run/media"];

/// The person's own folders, by the names their desktop gives them: `~/.config/user-dirs.dirs`
/// (xdg-user-dirs: `XDG_DOCUMENTS_DIR="$HOME/Documents"` lines), with `$HOME` put in. The desktop
/// and the templates folder are the person's too; a line naming the home itself is left out (the
/// home is not a person's folder: it holds every program's settings).
pub fn user_dirs(home: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        if !key.starts_with("XDG_") || !key.ends_with("_DIR") {
            continue;
        }
        let v = value.trim().trim_matches('"');
        let path = match v.strip_prefix("$HOME") {
            Some(rest) => format!("{home}{rest}"),
            None if v.starts_with('/') => v.to_string(),
            None => continue,
        };
        let path = path.trim_end_matches('/').to_string();
        if path == home.trim_end_matches('/') || path.is_empty() || out.contains(&path) {
            continue;
        }
        out.push(path);
    }
    out
}

/// The folders a person has when `user-dirs.dirs` is not there (xdg-user-dirs' defaults).
pub const DEFAULT_USER_DIRS: [&str; 8] = ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos", "Public", "Templates"];

/// The whole list for one box: the system to read and run, the shared places, the person's
/// folders, the box itself, the person's cache (fonts' caches), and the runtime folder (the
/// screen's and sound's sockets live there).
pub fn rules(home: &str, boxdir: &str, user_dirs: &[String], runtime: Option<&str>) -> Vec<Rule> {
    let mut r = Vec::new();
    let mut add = |path: String, access: Access| {
        if !r.iter().any(|x: &Rule| x.path == path) {
            r.push(Rule { path, access });
        }
    };
    for p in SYSTEM_RUN {
        add(p.into(), Access::ReadRun);
    }
    for p in SYSTEM_READ {
        add(p.into(), Access::Read);
    }
    for p in SHARED_WRITE {
        add(p.into(), Access::All);
    }
    for d in user_dirs {
        add(d.clone(), Access::All);
    }
    add(format!("{home}/.cache"), Access::All);
    // where the person's folders are (Wine links its own Documents, Desktop... to them), and
    // nothing else of the home's settings
    add(format!("{home}/.config/user-dirs.dirs"), Access::Read);
    add(format!("{home}/.config/user-dirs.locale"), Access::Read);
    if let Some(rt) = runtime {
        add(rt.into(), Access::All);
    }
    add(boxdir.into(), Access::All);
    // the box's own /tmp (crate's `ns`): mounted over /tmp, a path in it climbs to the mount
    // point, not through the box, so the box's rule does not reach it; its own rule does
    add(format!("{boxdir}/tmp"), Access::All);
    r
}

/// Whether `path` lies beneath (or is) one of the rules' paths, and with what: the strongest
/// access of those that hold it. What the kernel will decide, said in plain code for the tests.
pub fn allowed(rules: &[Rule], path: &str) -> Option<Access> {
    let rank = |a: Access| match a {
        Access::Read => 0,
        Access::ReadRun => 1,
        Access::All => 2,
    };
    rules
        .iter()
        .filter(|r| path == r.path || path.strip_prefix(r.path.as_str()).is_some_and(|rest| rest.starts_with('/')))
        .map(|r| r.access)
        .max_by_key(|a| rank(*a))
}
