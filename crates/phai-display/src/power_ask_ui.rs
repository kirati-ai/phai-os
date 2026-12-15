// Made by Phai Studio from power_ask.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "PowerAsk",
    title: "ปิดเครื่อง",
    size: [420, 176],
    controls: &[
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [0, 0, 420, 176], anchor: 15, class: "card", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "sign", text: "", bounds: [22, 20, 24, 24], anchor: 3, class: "", image: "power", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ปิดเครื่องตอนนี้ไหม", bounds: [56, 18, 344, 24], anchor: 7, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "โปรแกรมที่ยังเปิดอยู่: สมุดจด, ไฟล์", bounds: [56, 48, 344, 20], anchor: 7, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "more", text: "บันทึกงานที่ค้างไว้ก่อน แล้วค่อยปิดเครื่อง", bounds: [56, 70, 344, 20], anchor: 7, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "count", text: "จะปิดเองใน 60 วินาที", bounds: [56, 96, 344, 20], anchor: 7, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "force", text: "บังคับปิด", bounds: [16, 128, 136, 34], anchor: 9, class: "danger outline", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิก", bounds: [196, 128, 100, 34], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "go", text: "ปิดเครื่อง", bounds: [304, 128, 100, 34], anchor: 12, class: "danger", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("cancel.Text", "Cancel"),
    ("count.Text", "Shutting down by itself in 60 seconds"),
    ("force.Text", "Force shut down"),
    ("form.Title", "Shut down"),
    ("go.Text", "Shut down"),
    ("line.Text", "Still open: Notes, Files"),
    ("more.Text", "Shut down: each program asks to save your work first"),
    ("title.Text", "Shut down now?"),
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
pub trait PowerAskEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: PowerAskEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
