//! `phai exe FILE`: a Windows program (.exe, .msi) opened as Phai Desktop opens them, so a person
//! never needs to know Wine is there: double-clicked in the file manager it comes here
//! (/usr/share/applications/phai-exe.desktop). Wine as the menu's แอป Windows starts it: on Phai's
//! screen (Wine's Wayland driver, or X11 when the settings say so), no download prompts for Mono or
//! Gecko, English menus (Wine's own fonts draw Thai menus as boxes; Thai inside programs is drawn).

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

/// The environment Wine gets: (name, value) to set; LANG and LC_ALL are taken away.
pub fn env() -> [(&'static str, &'static str); 2] {
    [("WINEDLLOVERRIDES", "mscoree,mshtml="), ("WINEDEBUG", "-all")]
}

#[cfg(unix)]
pub fn run(file: &str) -> std::process::ExitCode {
    use std::os::unix::process::CommandExt;
    let path = std::path::Path::new(file);
    if !path.is_file() {
        eprintln!("phai exe: {file}: no such file");
        return std::process::ExitCode::FAILURE;
    }
    let g = graphics(&std::fs::read_to_string(SETTINGS).unwrap_or_default());
    let wine = |args: &[&str]| {
        let mut c = std::process::Command::new("wine");
        c.args(args).envs(env()).env_remove("LANG").env_remove("LC_ALL").env_remove("DISPLAY");
        c
    };
    let _ = wine(&["reg", "add", r"HKCU\Software\Wine\Drivers", "/v", "Graphics", "/d", g, "/f"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    // `start /unix` opens it as Windows would: an .exe runs, an .msi goes to msiexec
    let e = wine(&["start", "/unix", file]).exec();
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
}
