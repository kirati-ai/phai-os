//! Others' programs (GTK: Firefox, LibreOffice, Thunar) in the person's look, light or dark (the owner's
//! photograph, 2026-12-19: LibreOffice black under a light theme). etc/skel's gtk.css says which part
//! takes which of nine named colours; [`FILE`] says what the nine are now. phai-display writes it just
//! before it starts a program, under /run (its own folder: nothing is written in a person's home as
//! root). A program already open keeps the colours it started with.

use phai_surface::look::{self, Look, Palette};
use phai_theme::{standard::contrast, Color};

/// What gtk.css imports, after its own dark colours (phai-dark.css), so it wins when it is there.
pub const FILE: &str = "/run/phai-look/gtk.css";

const WHITE: Color = Color::rgb(255, 255, 255);
const BLACK: Color = Color::rgb(0, 0, 0);

/// The look now; Phai's own dark grove when none was chosen.
fn palette() -> Palette {
    look::palette().unwrap_or_else(|| Look::default().palette(12, None))
}

/// GTK_THEME and ADW_DEBUG_COLOR_SCHEME for a program about to start.
pub fn theme() -> (&'static str, &'static str) {
    if palette().light { ("Adwaita", "prefer-light") } else { ("Adwaita:dark", "prefer-dark") }
}

/// The nine colours, as GTK 3 and 4 read them.
pub fn colours(p: &Palette) -> String {
    let w = Color { a: 255, ..p.window };
    let text = Color { a: 255, ..p.text };
    // toward the words' side for what stands out, away from it for where one writes
    let (up, down) = if p.light { (BLACK, WHITE) } else { (WHITE, BLACK) };
    // what is chosen carries white words: the accent deepened until they read (WCAG's 4.5)
    let mut chosen = Color { a: 255, ..p.accent };
    for _ in 0..40 {
        if contrast(chosen, WHITE) >= 4.5 {
            break;
        }
        chosen = chosen.mix(BLACK, 0.05);
    }
    let all = [
        ("phai_window", w),
        ("phai_base", w.mix(down, if p.light { 0.6 } else { 0.25 })),
        ("phai_bar", w.mix(up, 0.04)),
        ("phai_text", text),
        ("phai_border", w.mix(text, 0.18)),
        ("phai_button", w.mix(text, 0.10)),
        ("phai_button_hover", w.mix(text, 0.17)),
        ("phai_chosen", chosen),
        ("phai_accent", Color { a: 255, ..p.accent }),
    ];
    all.iter().map(|(n, c)| format!("@define-color {n} #{:02x}{:02x}{:02x};\n", c.r, c.g, c.b)).collect()
}

/// [`FILE`] written when the look is not the one written last. What cannot be written leaves the
/// programs Phai's dark.
#[cfg(target_os = "linux")]
pub fn write() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let now = colours(&palette());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == now {
        return;
    }
    let file = std::path::Path::new(FILE);
    let dir = file.parent().unwrap_or(file);
    let part = dir.join("gtk.css.part");
    let done = std::fs::DirBuilder::new().recursive(true).mode(0o755).create(dir)
        .and_then(|_| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)))
        .and_then(|_| std::fs::write(&part, &now))
        .and_then(|_| std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o644)))
        .and_then(|_| std::fs::rename(&part, file));
    match done {
        Ok(()) => *last = now,
        Err(e) => eprintln!("phai-display: {FILE}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_surface::look::{Mode, PRESETS};

    fn named(css: &str, n: &str) -> Color {
        let v = css.lines().find_map(|l| l.strip_prefix(&format!("@define-color {n} #"))).unwrap_or_else(|| panic!("{n}"));
        let h = |i: usize| u8::from_str_radix(&v[i..i + 2], 16).unwrap();
        Color::rgb(h(0), h(2), h(4))
    }

    /// Every ready theme, light and dark: words read on the window, the page, the bars and the buttons,
    /// and white on what is chosen.
    #[test]
    fn words_read_in_every_look() {
        for preset in PRESETS.iter() {
            for mode in [Mode::Light, Mode::Dark] {
                let l = Look { mode, ..Look::default().choose(preset.id) };
                let css = colours(&l.palette(12, None));
                let text = named(&css, "phai_text");
                for on in ["phai_window", "phai_base", "phai_bar", "phai_button", "phai_button_hover"] {
                    assert!(contrast(text, named(&css, on)) >= 4.5, "{} {mode:?}: {on}", preset.id);
                }
                assert!(contrast(WHITE, named(&css, "phai_chosen")) >= 4.5, "{} {mode:?}", preset.id);
            }
        }
    }

    /// What the desktop's sheet says in amber, emerald, red, blue or violet reads on the window of every
    /// ready theme, light and dark.
    #[test]
    fn states_read_in_every_look() {
        let sheet = phai_theme::Theme::parse(include_str!("desktop.css")).unwrap();
        for preset in PRESETS.iter() {
            for mode in [Mode::Light, Mode::Dark] {
                let l = Look { mode, ..Look::default().choose(preset.id) };
                let t = sheet.with_system(&l.vars(12, None));
                let window = t.var_color("--window").unwrap();
                for v in ["--success-text", "--warning-text", "--danger-text", "--info-text", "--secondary-text"] {
                    let c = t.var_color(v).unwrap_or_else(|| panic!("{v}"));
                    assert!(contrast(c, window) >= 4.4, "{} {mode:?}: {v} {:.1}", preset.id, contrast(c, window));
                }
            }
        }
    }

    /// gtk.css uses no colour this file or the dark one beside it does not name, and imports both; the
    /// copies under etc/xdg are the same.
    #[test]
    fn the_sheets_use_the_named_colours() {
        let etc = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/iso/overlay/etc");
        let now = colours(&palette());
        for g in ["gtk-3.0", "gtk-4.0"] {
            let dir = etc.join("skel/.config").join(g);
            let css = std::fs::read_to_string(dir.join("gtk.css")).unwrap();
            let dark = std::fs::read_to_string(dir.join("phai-dark.css")).unwrap();
            assert!(css.contains("@import url(\"phai-dark.css\");") && css.contains(&format!("@import url(\"file://{FILE}\");")), "{g}");
            for w in css.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '@')).filter_map(|w| w.strip_prefix("@phai_")) {
                named(&now, &format!("phai_{w}"));
                named(&dark, &format!("phai_{w}"));
            }
            for f in ["gtk.css", "phai-dark.css", "settings.ini"] {
                assert_eq!(std::fs::read(dir.join(f)).unwrap(), std::fs::read(etc.join("xdg").join(g).join(f)).unwrap(), "{g}/{f}");
            }
        }
    }
}
