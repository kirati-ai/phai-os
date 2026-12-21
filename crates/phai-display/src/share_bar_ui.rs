// Made by Phai Studio from share_bar.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "ShareBar",
    title: "มีคนเข้ามาช่วยเครื่องนี้",
    size: [440, 44],
    controls: &[
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [0, 0, 440, 44], anchor: 15, class: "card sm", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "sign", text: "", bounds: [14, 10, 24, 24], anchor: 3, class: "", image: "eye", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "123 456 789 กำลังควบคุมเครื่องนี้", bounds: [48, 3, 300, 20], anchor: 7, class: "", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "hint", text: "ตั้งแต่ 14:05 · Win+Esc หยุดทันที", bounds: [48, 22, 300, 18], anchor: 7, class: "dim", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "stop", text: "หยุด", bounds: [360, 7, 68, 30], anchor: 6, class: "danger", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "Someone is helping on this machine"),
    ("hint.Text", "Since 14:05 · Win+Esc stops at once"),
    ("state.Text", "123 456 789 is controlling this machine"),
    ("stop.Text", "Stop"),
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
pub const OWN_CSS: &str = "#state { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait ShareBarEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: ShareBarEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
