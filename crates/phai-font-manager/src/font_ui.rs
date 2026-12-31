// Made by Phai Studio from font.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Font",
    title: "ฟอนต์",
    size: [600, 410],
    controls: &[
        Control { kind: Kind::Label, id: "family", text: "", bounds: [20, 14, 560, 34], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "about", text: "", bounds: [20, 50, 560, 24], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "sample", text: "", bounds: [20, 84, 560, 236], anchor: 15, class: "card", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "status", text: "", bounds: [20, 326, 560, 26], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "install_me", text: "ติดตั้งสำหรับฉัน", bounds: [20, 358, 196, 38], anchor: 9, class: "primary", image: "install", font_size: 0, bold: false, on_click: "install_me" },
        Control { kind: Kind::Button, id: "install_all", text: "ติดตั้งให้ทุกคนในเครื่อง", bounds: [224, 358, 236, 38], anchor: 9, class: "", image: "user", font_size: 0, bold: false, on_click: "install_all" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "Font"),
    ("install_all.Text", "Install for everyone"),
    ("install_me.Text", "Install for me"),
];

/// The form's words in `lang` (`en`); none when it has none in that language: its own then.
pub fn words(lang: &str) -> Option<phai_surface::words::Table> {
    match lang {
        "en" => Some(WORDS_EN),
        _ => None,
    }
}

/// Shows the form in `lang` (`en`; empty, or one it has no words in: its own, Thai): every
/// word changes at once, on the next drawing.
pub fn set_language(live: &mut phai_surface::Live, lang: &str) {
    live.set_words(lang, words(lang));
}

/// The form's title in the language of `table` (`live.words`).
pub fn title_in(table: Option<phai_surface::words::Table>) -> &'static str {
    phai_surface::words::word(table, "form.Title", FORM.title)
}

/// The form's theme as designed (its `theme`, the project's sheet): laid over Phai OS's own look.
pub const THEME_CSS: &str = "";
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait FontEvents {
    fn install_me(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn install_all(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: FontEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "install_me" => events.install_me(c),
        "install_all" => events.install_all(c),
        _ => {}
    }
}
