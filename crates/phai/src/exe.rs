//! `phai exe FILE`: a Windows program (.exe, .msi) opened as Phai Desktop opens them, so a person
//! never needs to know Wine is there: double-clicked in the file manager it comes here
//! (/usr/share/applications/phai-exe.desktop). Wine as the menu's แอป Windows starts it: on Phai's
//! screen (Wine's Wayland driver, or X11 when the settings say so), no download prompts for Mono or
//! Gecko, and Wine's own menus and dialogs in Thai (THAI_FONTS).

/// Where the Desktop's settings window writes (crates/phai-display, Settings::to_text).
pub const SETTINGS: &str = "/etc/phai/desktop.conf";

/// Wine's graphics driver from the Desktop's settings text: "x11" when `wine_wayland = no`.
pub fn graphics(settings: &str) -> &'static str {
    let off = settings.lines().any(|l| {
        let mut kv = l.splitn(2, '=').map(str::trim);
        kv.next() == Some("wine_wayland") && kv.next() == Some("no")
    });
    if off {
        "x11"
    } else {
        "wayland"
    }
}

/// A path `phai` may take as a Windows program: it ends in .exe, .msi or .com and is a file. The
/// kernel hands one here when it is run (phai-display's binfmt_misc rule for "MZ").
pub fn is_windows_program(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".exe", ".msi", ".com"].iter().any(|e| lower.ends_with(e)) && std::path::Path::new(path).is_file()
}

/// The environment Wine gets: (name, value) to set; LANG stays (th_TH.UTF-8: Wine's own menus in Thai).
pub fn env() -> [(&'static str, &'static str); 2] {
    [("WINEDLLOVERRIDES", "mscoree,mshtml="), ("WINEDEBUG", "-all")]
}

/// Wine's font substitutes (HKLM FontSubstitutes, as Windows keeps them): the faces Wine's menus,
/// title bars and dialogs ask for, to Sarabun (Google's, OFL, Thai and Latin in one font, in
/// /usr/share/fonts/google-thai). Without them Wine's menus ask for its own Tahoma, which has no
/// Thai, and Thai menus are boxes: desktop/tools/wine-font measured 9 of 15 glyphs missing
/// ("ไฟล์ แก้ไข Edit"), none with these (2026-12-04).
pub const THAI_FONTS: &str = "REGEDIT4\r\n\r\n[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\Windows NT\\CurrentVersion\\FontSubstitutes]\r\n\
\"MS Shell Dlg\"=\"Sarabun\"\r\n\
\"MS Shell Dlg 2\"=\"Sarabun\"\r\n\
\"Tahoma\"=\"Sarabun\"\r\n\
\"MS Sans Serif\"=\"Sarabun\"\r\n\
\"Microsoft Sans Serif\"=\"Sarabun\"\r\n\
\"Segoe UI\"=\"Sarabun\"\r\n";

/// The file in a Wine prefix that says THAI_FONTS is in it (the number: THAI_FONTS' version).
pub const THAI_MARK: &str = ".phai-thai-1";

/// `phai wine-prepare [wayland|x11]`: Wine set up as Phai Desktop runs it, before a Windows
/// program starts: its graphics driver (the settings' choice when none is given), and once in each
/// prefix the Thai font substitutes.
#[cfg(unix)]
pub fn prepare(graphics_given: Option<&str>) -> std::process::ExitCode {
    let g = graphics_given.unwrap_or_else(|| graphics(&std::fs::read_to_string(SETTINGS).unwrap_or_default()));
    let quiet = |args: &[&str]| {
        std::process::Command::new("wine").args(args).envs(env()).env_remove("DISPLAY").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
    };
    let _ = quiet(&["reg", "add", r"HKCU\Software\Wine\Drivers", "/v", "Graphics", "/d", g, "/f"]);
    let prefix = std::env::var_os("WINEPREFIX").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".wine")));
    if let Some(mark) = prefix.map(|p| p.join(THAI_MARK)) {
        if !mark.exists() {
            let file = std::env::temp_dir().join(format!("phai-thai-{}.reg", std::process::id()));
            if std::fs::write(&file, THAI_FONTS).is_ok() && quiet(&["regedit", "/S", &file.to_string_lossy()]) {
                let _ = std::fs::write(&mark, "Wine's Thai font substitutes are in this prefix (phai wine-prepare)\n");
            }
            let _ = std::fs::remove_file(&file);
        }
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(unix))]
pub fn prepare(_graphics: Option<&str>) -> std::process::ExitCode {
    eprintln!("phai wine-prepare runs on Phai Desktop");
    std::process::ExitCode::FAILURE
}

#[cfg(unix)]
pub fn run(file: &str) -> std::process::ExitCode {
    use std::os::unix::process::CommandExt;
    let path = std::path::Path::new(file);
    if !path.is_file() {
        eprintln!("phai exe: {file}: no such file");
        return std::process::ExitCode::FAILURE;
    }
    let _ = prepare(None);
    // `start /unix` opens it as Windows would: an .exe runs, an .msi goes to msiexec
    let e = std::process::Command::new("wine").args(["start", "/unix", file]).envs(env()).env_remove("DISPLAY").exec();
    eprintln!("phai exe: wine: {e}");
    std::process::ExitCode::FAILURE
}

#[cfg(not(unix))]
pub fn run(_file: &str) -> std::process::ExitCode {
    eprintln!("phai exe runs on Phai Desktop");
    std::process::ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_choose_the_driver() {
        assert_eq!(graphics(""), "wayland");
        assert_eq!(graphics("# Phai Desktop's settings\nthai_layout = kedmanee\nwine_wayland = yes\n"), "wayland");
        assert_eq!(graphics("wine_wayland = no\n"), "x11");
        assert_eq!(graphics("wine_wayland=no"), "x11");
        assert!(env().contains(&("WINEDLLOVERRIDES", "mscoree,mshtml=")), "no Mono or Gecko download prompt");
        assert!(!is_windows_program("status") && !is_windows_program("/nowhere/x.exe"));
    }

    #[test]
    fn wine_gets_thai_menu_fonts() {
        // a .reg file as regedit reads it: the header, the key, one value per line
        let lines: Vec<&str> = THAI_FONTS.split("\r\n").collect();
        assert_eq!(lines[0], "REGEDIT4");
        assert_eq!(lines[2], r"[HKEY_LOCAL_MACHINE\Software\Microsoft\Windows NT\CurrentVersion\FontSubstitutes]");
        for face in ["MS Shell Dlg", "MS Shell Dlg 2", "Tahoma", "Segoe UI"] {
            assert!(lines.contains(&format!("\"{face}\"=\"Sarabun\"").as_str()), "{face}");
        }
        assert!(THAI_FONTS.ends_with("\r\n"));
    }
}
