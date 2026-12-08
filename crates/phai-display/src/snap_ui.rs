// Made by Phai Studio from snap.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Snap",
    title: "จัดหน้าต่าง",
    size: [390, 168],
    controls: &[
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [0, 0, 390, 168], anchor: 15, class: "card sm", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "heading", text: "จัดหน้าต่าง", bounds: [14, 7, 200, 20], anchor: 3, class: "dim", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "half_left", text: "", bounds: [14, 36, 38, 114], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "half_right", text: "", bounds: [56, 36, 38, 114], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "wide_left", text: "", bounds: [108, 36, 52, 114], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "narrow_right", text: "", bounds: [164, 36, 24, 114], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "third_left", text: "", bounds: [202, 36, 24, 114], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "third_middle", text: "", bounds: [230, 36, 24, 114], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "third_right", text: "", bounds: [258, 36, 24, 114], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "quarter_top_left", text: "", bounds: [296, 36, 38, 55], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "quarter_top_right", text: "", bounds: [338, 36, 38, 55], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "quarter_bottom_left", text: "", bounds: [296, 95, 38, 55], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "quarter_bottom_right", text: "", bounds: [338, 95, 38, 55], anchor: 3, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "Snap windows"),
    ("heading.Text", "Snap windows"),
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
pub trait SnapEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SnapEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
