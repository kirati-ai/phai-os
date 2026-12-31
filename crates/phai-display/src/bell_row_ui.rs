// Made by Phai Studio from bell_row.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "BellRow",
    title: "แจ้งเตือนหนึ่งเรื่อง",
    size: [392, 94],
    controls: &[
        Control { kind: Kind::Panel, id: "over", text: "", bounds: [16, 0, 360, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "icon", text: "", bounds: [16, 12, 30, 30], anchor: 3, class: "tile tile-green", image: "update", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "มีรุ่นใหม่ 1.0.1", bounds: [58, 9, 262, 20], anchor: 7, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "time", text: "13:40", bounds: [326, 10, 50, 18], anchor: 6, class: "dim right", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "สตูดิโอไผ่มากับเครื่อง", bounds: [58, 30, 318, 18], anchor: 7, class: "dim", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "go", text: "ดูว่ามีอะไรใหม่", bounds: [58, 56, 136, 30], anchor: 3, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "later", text: "ไว้ทีหลัง", bounds: [202, 56, 96, 30], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "One notice"),
    ("go.Text", "What's new"),
    ("later.Text", "Later"),
    ("line.Text", "Phai Studio is included"),
    ("title.Text", "New version 1.0.1"),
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
pub const THEME_CSS: &str = include_str!("desktop.css");
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait BellRowEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: BellRowEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
