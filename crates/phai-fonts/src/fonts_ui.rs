// Made by Phai Studio from fonts.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Fonts",
    title: "ฟอนต์ไผ่ · Phai Fonts",
    size: [760, 520],
    controls: &[
        Control { kind: Kind::Edit, id: "search", text: "ค้นหาฟอนต์", bounds: [16, 14, 280, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "thai_only", text: "มีภาษาไทย", bounds: [308, 18, 140, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "filter" },
        Control { kind: Kind::Label, id: "count", text: "", bounds: [456, 18, 288, 28], anchor: 7, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "fonts", text: "ไม่มีฟอนต์ที่ตรงกับที่ค้นหา", bounds: [16, 60, 330, 396], anchor: 11, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "sample", text: "", bounds: [356, 60, 388, 396], anchor: 15, class: "card", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "ติดตั้งฟอนต์ใหม่: เปิดไฟล์ .ttf หรือ .otf ในไฟล์", bounds: [16, 470, 596, 28], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "remove", text: "เอาออก", bounds: [624, 466, 120, 38], anchor: 12, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("fonts.Text", "No font matches"),
    ("form.Title", "Phai Fonts"),
    ("note.Text", "To install a font, open its .ttf or .otf file in Files"),
    ("remove.Text", "Remove"),
    ("search.Text", "Search fonts"),
    ("thai_only.Text", "Has Thai"),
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
pub trait FontsEvents {
    fn filter(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: FontsEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "filter" => events.filter(c),
        "remove" => events.remove(c),
        _ => {}
    }
}
