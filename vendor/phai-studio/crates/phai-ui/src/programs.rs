//! A program's place in the system's list of programs, made and taken away by the program itself:
//! what a web browser does when it installs a site as an app (Phai Browser, docs/webapps.md), and
//! what any Phai program may do for a part of itself. The same call on every system; what it
//! writes is each system's own:
//!
//! - Windows: a shortcut in this user's Start menu (`Programs\<name>.lnk`) whose windows are their
//!   own program on the taskbar (its AppUserModelID), and an entry in Settings > Apps that removes
//!   it (`HKCU\...\Uninstall\<id>`, running the command given);
//! - Linux and Phai OS: a desktop entry (`~/.local/share/applications/<id>.desktop`, the Desktop
//!   Entry Specification), its windows matched by `StartupWMClass` (the Wayland app id).
//!
//! Only this user's places are written: no administrator is asked.

use std::path::{Path, PathBuf};

/// A program to list.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Its id: letters, digits, `.`, `-`, `_` only (the file's and the registry key's name, the
    /// taskbar's program id). Phai Browser's apps: `Phai.WebApp.<key>`.
    pub id: String,
    /// Its name as people see it (the Start menu's words).
    pub name: String,
    /// What it is, a line (under the pointer).
    pub about: String,
    /// The file it starts, and with what.
    pub exe: PathBuf,
    pub args: Vec<String>,
    /// Its icon: an `.ico` on Windows, a `.png` elsewhere.
    pub icon: PathBuf,
    /// What removes it (Settings > Apps' Uninstall on Windows), when it can be removed so.
    pub uninstall: Option<Vec<String>>,
    /// Who made it (Settings > Apps' publisher): the site, for a web app.
    pub publisher: String,
}

impl Entry {
    fn checked(&self) -> Result<(), String> {
        if self.id.is_empty() || self.id.len() > 120 || !self.id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
            return Err(format!("not an id: {:?}", self.id));
        }
        if self.name.trim().is_empty() {
            return Err("no name".into());
        }
        Ok(())
    }
}

/// A name as a file may be called on every system: what Windows forbids replaced, cut to 80
/// characters, never empty nor a device's name.
pub fn file_name(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    s = s.trim().trim_end_matches(['.', ' ']).chars().take(80).collect();
    let upper = s.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or("");
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&base) || ((base.starts_with("COM") || base.starts_with("LPT")) && base.len() == 4 && base.as_bytes()[3].is_ascii_digit());
    if s.is_empty() || device {
        s = format!("_{s}");
    }
    s
}

/// A command line as Windows reads it back (CommandLineToArgvW's rules): each argument quoted
/// when it needs to be, backslashes before a quote doubled.
pub fn windows_args(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if !a.is_empty() && !a.contains([' ', '\t', '"']) {
                return a.clone();
            }
            let mut out = String::from("\"");
            let mut slashes = 0;
            for c in a.chars() {
                match c {
                    '\\' => slashes += 1,
                    '"' => {
                        out.push_str(&"\\".repeat(slashes * 2 + 1));
                        out.push('"');
                        slashes = 0;
                    }
                    c => {
                        out.push_str(&"\\".repeat(slashes));
                        out.push(c);
                        slashes = 0;
                    }
                }
            }
            out.push_str(&"\\".repeat(slashes * 2));
            out.push('"');
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A desktop entry's `Exec` (the Desktop Entry Specification): each argument quoted, `"`, `` ` ``,
/// `$` and `\` escaped inside quotes, `%` doubled (a field code otherwise).
pub fn exec_line(exe: &Path, args: &[String]) -> String {
    std::iter::once(exe.to_string_lossy().into_owned())
        .chain(args.iter().cloned())
        .map(|a| {
            let mut out = String::from("\"");
            for c in a.chars() {
                match c {
                    '"' | '`' | '$' | '\\' => {
                        out.push('\\');
                        out.push(c);
                    }
                    '%' => out.push_str("%%"),
                    c => out.push(c),
                }
            }
            out.push('"');
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A value of a desktop entry's line: one line, its backslash and line breaks escaped.
fn desktop_value(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

/// The desktop entry for `e`.
pub fn desktop_entry(e: &Entry) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.5\nName={}\nComment={}\nExec={}\nIcon={}\nTerminal=false\nStartupWMClass={}\nCategories=Network;\nX-Phai-Publisher={}\n",
        desktop_value(&e.name),
        desktop_value(&e.about),
        exec_line(&e.exe, &e.args),
        desktop_value(&e.icon.to_string_lossy()),
        e.id,
        desktop_value(&e.publisher)
    )
}

/// Where this user's programs are listed: the Start menu's Programs folder on Windows, the
/// applications folder elsewhere (`$XDG_DATA_HOME/applications`).
pub fn folder() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Microsoft\\Windows\\Start Menu\\Programs"))
    } else {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
        Some(data.join("applications"))
    }
}

/// The file that lists `e` (`<name>.lnk` on Windows, `<id>.desktop` elsewhere).
pub fn file_of(e: &Entry) -> Option<PathBuf> {
    let dir = folder()?;
    Some(if cfg!(windows) { dir.join(format!("{}.lnk", file_name(&e.name))) } else { dir.join(format!("{}.desktop", e.id)) })
}

/// Lists `e` among the system's programs (written over when it is there). The files written.
pub fn add(e: &Entry) -> Result<Vec<PathBuf>, String> {
    e.checked()?;
    let at = file_of(e).ok_or("no folder of programs on this system")?;
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    #[cfg(windows)]
    {
        crate::taskbar::make_shortcut(&at, &e.exe, &windows_args(&e.args), Some((&e.icon, 0)), &e.about, Some(&e.id))?;
        if let Some(cmd) = &e.uninstall {
            let line = format!("\"{}\" {}", e.exe.display(), windows_args(cmd));
            registry::write_uninstall(e, &line)?;
        }
    }
    #[cfg(not(windows))]
    {
        let part = at.with_extension("desktop.part");
        std::fs::write(&part, desktop_entry(e)).map_err(|err| format!("{}: {err}", part.display()))?;
        std::fs::rename(&part, &at).map_err(|err| format!("{}: {err}", at.display()))?;
    }
    Ok(vec![at])
}

/// Takes `e` out of the system's list (nothing there: nothing to do). Its name must be the one it
/// was added with (the shortcut is named by it on Windows).
pub fn remove(e: &Entry) -> Result<(), String> {
    e.checked()?;
    if let Some(at) = file_of(e) {
        match std::fs::remove_file(&at) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("{}: {err}", at.display())),
        }
    }
    #[cfg(windows)]
    registry::remove_uninstall(&e.id);
    Ok(())
}

#[cfg(windows)]
mod registry {
    //! Settings > Apps' entry, in this user's part of the registry (raw advapi32, as the rest of
    //! phai-ui's Windows calls).
    use std::ffi::c_void;

    const HKEY_CURRENT_USER: isize = 0x80000001u32 as i32 as isize;
    const KEY_WRITE: u32 = 0x20006;
    const REG_SZ: u32 = 1;
    const REG_DWORD: u32 = 4;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(key: isize, sub: *const u16, reserved: u32, class: *const u16, options: u32, sam: u32, security: *const c_void, out: *mut isize, disposition: *mut u32) -> i32;
        fn RegSetValueExW(key: isize, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> i32;
        fn RegCloseKey(key: isize) -> i32;
        fn RegDeleteTreeW(key: isize, sub: *const u16) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn path(id: &str) -> String {
        format!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{id}")
    }

    pub fn write_uninstall(e: &super::Entry, command: &str) -> Result<(), String> {
        let mut key = 0isize;
        let r = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, wide(&path(&e.id)).as_ptr(), 0, std::ptr::null(), 0, KEY_WRITE, std::ptr::null(), &mut key, std::ptr::null_mut()) };
        if r != 0 {
            return Err(format!("the registry refused ({r})"));
        }
        let text = |name: &str, value: &str| {
            let v = wide(value);
            unsafe { RegSetValueExW(key, wide(name).as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32) };
        };
        text("DisplayName", &e.name);
        text("DisplayIcon", &e.icon.to_string_lossy());
        text("Publisher", &e.publisher);
        text("UninstallString", command);
        let one = 1u32.to_le_bytes();
        for flag in ["NoModify", "NoRepair"] {
            unsafe { RegSetValueExW(key, wide(flag).as_ptr(), 0, REG_DWORD, one.as_ptr(), 4) };
        }
        unsafe { RegCloseKey(key) };
        Ok(())
    }

    pub fn remove_uninstall(id: &str) {
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&path(id)).as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        Entry { id: "Phai.WebApp.0123456789abcdef".into(), name: "ร้าน: ไผ่?".into(), about: "ร้านไผ่\nshop.example".into(), exe: PathBuf::from("/opt/phai/phai browser"), args: vec!["--app".into(), "0123456789abcdef".into(), "https://shop.example/a b?x=1%20".into()], icon: PathBuf::from("/home/a/icon.png"), uninstall: Some(vec!["--uninstall-app".into(), "0123456789abcdef".into()]), publisher: "shop.example".into() }
    }

    #[test]
    fn names_fit_every_system() {
        assert_eq!(file_name("ร้าน: ไผ่?"), "ร้าน_ ไผ่_");
        assert_eq!(file_name("  a/b\\c.  "), "a_b_c");
        assert_eq!(file_name("CON"), "_CON");
        assert_eq!(file_name("com1.txt"), "_com1.txt");
        assert_eq!(file_name("..."), "_");
        assert_eq!(file_name(&"ก".repeat(300)).chars().count(), 80);
        let mut bad = entry();
        bad.id = "a b".into();
        assert!(add(&bad).is_err() && remove(&bad).is_err());
        bad.id = "ok".into();
        bad.name = "  ".into();
        assert!(add(&bad).is_err());
    }

    #[test]
    fn command_lines_read_back_as_given() {
        assert_eq!(windows_args(&["--app".into(), "k".into()]), "--app k");
        assert_eq!(windows_args(&["a b".into(), "".into(), r#"say "hi""#.into(), r"C:\dir\".into()]), r#""a b" "" "say \"hi\"" C:\dir\"#, "a backslash before no quote is itself");
        assert_eq!(windows_args(&[r"C:\my dir\".into()]), r#""C:\my dir\\""#, "doubled before the closing quote");
        let e = entry();
        assert_eq!(exec_line(&e.exe, &e.args), r#""/opt/phai/phai browser" "--app" "0123456789abcdef" "https://shop.example/a b?x=1%%20""#);
        assert_eq!(exec_line(Path::new("/x"), &["$HOME `a` \\ \"q\"".into()]), r#""/x" "\$HOME \`a\` \\ \"q\"""#);
        let d = desktop_entry(&e);
        assert!(d.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(d.contains("Name=ร้าน: ไผ่?\n") && d.contains("Comment=ร้านไผ่\\nshop.example\n"), "one line each: {d}");
        assert!(d.contains("StartupWMClass=Phai.WebApp.0123456789abcdef\n"));
        assert_eq!(d.lines().filter(|l| l.starts_with("Exec=")).count(), 1);
    }

    /// Listed and taken away in this user's real place: the file there, then gone (Windows' Start
    /// menu, or the applications folder); the registry entry with it on Windows.
    #[test]
    fn a_program_is_listed_and_taken_away() {
        let mut e = entry();
        e.id = format!("Phai.Test.{}", std::process::id());
        e.name = format!("phai-ui test {}", std::process::id());
        e.exe = std::env::current_exe().unwrap();
        let written = add(&e).unwrap();
        assert!(written.iter().all(|f| f.exists()), "{written:?}");
        remove(&e).unwrap();
        assert!(written.iter().all(|f| !f.exists()));
        remove(&e).unwrap();
    }
}
