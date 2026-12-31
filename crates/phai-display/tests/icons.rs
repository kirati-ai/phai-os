//! Phai OS's icon files (assets/), checked with Phai Studio's phai-icon: every icon passes, has a
//! 16 px file and a Thai name. (The check was phai-icon's own until phai-icon moved to Studio on
//! 2026-12-04; the files stay here, so their test does too.)

use phai_icon::{read, Kind};

/// The files in the repository: every icon passes, has a 16 px file and a Thai name.
#[test]
fn every_file_in_assets_is_a_phai_icon() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let names = std::fs::read_to_string(root.join("icons/names.txt")).unwrap();
    let names: Vec<(&str, &str)> = names.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(|l| l.split_once('=').map(|(a, b)| (a.trim(), b.trim())).unwrap()).collect();
    assert!(names.len() >= 27, "the Server round of docs/icons.md 3");
    for (name, thai) in &names {
        assert!(thai.chars().any(|c| ('\u{0e00}'..='\u{0e7f}').contains(&c)), "{name} has a Thai name");
        for (file, view) in [(format!("icons/{name}.svg"), 24.0), (format!("icons/16/{name}.svg"), 16.0)] {
            let text = std::fs::read_to_string(root.join(&file)).unwrap_or_else(|e| panic!("{file}: {e}"));
            match read(&text, Kind::Icon) {
                Ok(i) => assert_eq!(i.view, [0.0, 0.0, view, view], "{file}"),
                Err(p) => panic!("{file}: {}", p.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("; ")),
            }
        }
    }
    for f in std::fs::read_dir(root.join("icons")).unwrap().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if let Some(stem) = n.strip_suffix(".svg") {
            assert!(names.iter().any(|(m, _)| *m == stem), "{n} has a name in names.txt");
        }
    }
    for f in ["web", "mail", "window", "settings", "install", "files", "photos", "media", "calc", "text", "office", "terminal"] {
        let text = std::fs::read_to_string(root.join("apps").join(format!("{f}.svg"))).unwrap();
        read(&text, Kind::Mark).unwrap_or_else(|p| panic!("apps/{f}.svg: {p:?}"));
    }
    // files' kinds and the side's places (phai-files): every one in assets/files read and drawn
    for f in std::fs::read_dir(root.join("files")).unwrap().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(f.path()).unwrap();
        read(&text, Kind::Mark).unwrap_or_else(|p| panic!("files/{n}: {p:?}"));
        assert!(phai_display::app_icon(n.trim_end_matches(".svg"), 48).is_some(), "files/{n} is in phai-display's table");
    }
    let text = std::fs::read_to_string(root.join("mark/phai-os-logo.svg")).unwrap();
    read(&text, Kind::Logo).unwrap_or_else(|p| panic!("mark/phai-os-logo.svg: {p:?}"));
    let text = std::fs::read_to_string(root.join("mark/phai-os-mark.svg")).unwrap();
    read(&text, Kind::Mark).unwrap_or_else(|p| panic!("mark/phai-os-mark.svg: {p:?}"));
    assert!(phai_display::app_icon("logo", 128).is_some(), "the logo with light and shade");
    assert!(phai_display::app_icon("mark", 48).is_some() && phai_display::app_icon("mark", 24).is_some(), "the mark, large and small");
}
