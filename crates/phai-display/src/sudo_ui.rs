// Made by Phai Studio from sudo.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Sudo",
    title: "ยืนยันเจ้าของเครื่อง",
    size: [440, 240],
    controls: &[
        Control { kind: Kind::Picture, id: "face", text: "", bounds: [22, 20, 24, 24], anchor: 3, class: "warning", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ยืนยันว่าเป็นเจ้าของเครื่อง", bounds: [56, 18, 360, 24], anchor: 7, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "ใส่รหัสผ่านของ รุ่ง เพื่อเปิดเทอร์มินัลผู้ดูแล", bounds: [56, 46, 360, 20], anchor: 7, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "warn", text: "สิ่งที่เปิดจะทำได้ทุกอย่างกับเครื่องนี้", bounds: [56, 68, 360, 18], anchor: 7, class: "warning", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "", bounds: [24, 104, 392, 34], anchor: 7, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "code", text: "เลข 6 หลัก", bounds: [24, 104, 392, 34], anchor: 7, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "รหัสผ่านไม่ถูกต้อง", bounds: [24, 144, 392, 20], anchor: 7, class: "danger", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิก", bounds: [24, 188, 120, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "ok", text: "ตกลง", bounds: [296, 188, 120, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("cancel.Text", "Cancel"),
    ("code.Text", "6 digits"),
    ("form.Title", "Confirm the owner"),
    ("line.Text", "Type the password of Rung to open the admin terminal"),
    ("note.Text", "Wrong password"),
    ("ok.Text", "OK"),
    ("title.Text", "Confirm you own this machine"),
    ("warn.Text", "What opens can do anything to this machine"),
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
pub trait SudoEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SudoEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
