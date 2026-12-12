// Made by Phai Studio from view.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "View",
    title: "ดูรูปไผ่ · Phai Photos",
    size: [800, 560],
    controls: &[
        Control { kind: Kind::Panel, id: "picture", text: "", bounds: [0, 0, 800, 500], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "previous", text: "ก่อนหน้า", bounds: [12, 510, 124, 38], anchor: 9, class: "", image: "back", font_size: 0, bold: false, on_click: "previous" },
        Control { kind: Kind::Button, id: "next", text: "ถัดไป", bounds: [144, 510, 96, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "next" },
        Control { kind: Kind::Button, id: "turn", text: "หมุน", bounds: [248, 510, 100, 38], anchor: 9, class: "", image: "restart", font_size: 0, bold: false, on_click: "turn" },
        Control { kind: Kind::Label, id: "status", text: "", bounds: [356, 516, 432, 28], anchor: 13, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "Phai Photos"),
    ("next.Text", "Next"),
    ("previous.Text", "Previous"),
    ("turn.Text", "Rotate"),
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
pub trait ViewEvents {
    fn previous(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn next(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn turn(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: ViewEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "previous" => events.previous(c),
        "next" => events.next(c),
        "turn" => events.turn(c),
        _ => {}
    }
}
