// Made by Phai Studio from bell.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Bell",
    title: "แจ้งเตือน",
    size: [392, 190],
    controls: &[
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [0, 0, 392, 190], anchor: 15, class: "card md", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "แจ้งเตือน", bounds: [16, 13, 200, 20], anchor: 3, class: "", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::Button, id: "clear", text: "ล้างทั้งหมด", bounds: [276, 9, 100, 28], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "none", text: "ยังไม่มีแจ้งเตือน", bounds: [16, 82, 360, 20], anchor: 7, class: "dim center", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "quiet_name", text: "ห้ามรบกวน", bounds: [16, 159, 240, 20], anchor: 9, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "quiet", text: "", bounds: [330, 156, 46, 26], anchor: 12, class: "switch", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("clear.Text", "Clear all"),
    ("form.Title", "Notices"),
    ("none.Text", "No notices yet"),
    ("quiet_name.Text", "Do not disturb"),
    ("title.Text", "Notices"),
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
pub const OWN_CSS: &str = "#title { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait BellEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: BellEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
