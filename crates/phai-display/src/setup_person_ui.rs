// Made by Phai Studio from setup_person.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupPerson",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [560, 360],
    controls: &[
        Control { kind: Kind::Picture, id: "face", text: "", bounds: [22, 20, 24, 24], anchor: 3, class: "success", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ผู้ใช้เครื่องนี้", bounds: [56, 18, 480, 28], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "โปรแกรมทั้งหมดทำงานในชื่อนี้ ไม่ใช่ผู้ดูแลระบบ (root)", bounds: [56, 48, 480, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "รหัสผ่านสองช่องไม่ตรงกัน", bounds: [56, 48, 480, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "name_label", text: "ชื่อ", bounds: [24, 86, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "name", text: "ชื่อที่จะแสดง เขียนภาษาไทยได้", bounds: [170, 80, 366, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "login_label", text: "ชื่อเข้าระบบ", bounds: [24, 128, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "login", text: "ภาษาอังกฤษตัวเล็ก เช่น somchai", bounds: [170, 122, 366, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "password_label", text: "รหัสผ่าน", bounds: [24, 170, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "อย่างน้อย 4 ตัว", bounds: [170, 164, 366, 34], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "again_label", text: "รหัสผ่านอีกครั้ง", bounds: [24, 212, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "again", text: "ให้ตรงกับช่องบน", bounds: [170, 206, 366, 34], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_label", text: "ชื่อเครื่อง", bounds: [24, 254, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "machine", text: "ภาษาอังกฤษ ตัวเลข และ - เช่น office-1", bounds: [170, 248, 366, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "ย้อนกลับ", bounds: [20, 306, 120, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "start", text: "ติดตั้ง", bounds: [396, 306, 144, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("again.Text", "The same as above"),
    ("again_label.Text", "Password again"),
    ("back.Text", "Back"),
    ("form.Title", "Install Phai"),
    ("line.Text", "Every program runs as this person, not as the administrator (root)"),
    ("login.Text", "Small English letters, e.g. somchai"),
    ("login_label.Text", "User name"),
    ("machine.Text", "English letters, digits and -, e.g. office-1"),
    ("machine_label.Text", "Computer name"),
    ("name.Text", "The name shown; Thai is fine"),
    ("name_label.Text", "Name"),
    ("note.Text", "The two passwords are not the same"),
    ("password.Text", "At least 4 characters"),
    ("password_label.Text", "Password"),
    ("start.Text", "Install"),
    ("title.Text", "Who uses this computer"),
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
pub trait SetupPersonEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SetupPersonEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
