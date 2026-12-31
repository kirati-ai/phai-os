// Made by Phai Studio from setup_person.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupPerson",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [640, 450],
    controls: &[
        Control { kind: Kind::Label, id: "step1", text: "1 ภาษา", bounds: [48, 16, 64, 24], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step2", text: "2 เครือข่าย", bounds: [144, 16, 76, 24], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "step_now", text: "", bounds: [224, 16, 92, 24], anchor: 3, class: "group step", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step3", text: "3 ผู้ใช้", bounds: [224, 16, 92, 24], anchor: 3, class: "center", image: "", font_size: 10, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "step4", text: "4 ดิสก์", bounds: [320, 16, 80, 24], anchor: 3, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "tick1", text: "", bounds: [28, 20, 16, 16], anchor: 3, class: "success", image: "yes-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "tick2", text: "", bounds: [124, 20, 16, 16], anchor: 3, class: "success", image: "yes-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "logo", text: "", bounds: [550, 14, 70, 70], anchor: 6, class: "app", image: "logo", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ใครใช้เครื่องนี้", bounds: [24, 48, 510, 30], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "ชื่อเครื่องเติมให้เอง แก้ได้ทุกช่อง", bounds: [24, 78, 510, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "", bounds: [24, 78, 510, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "name_label", text: "ชื่อ", bounds: [24, 123, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "name", text: "ชื่อที่จะแสดง เขียนภาษาไทยได้", bounds: [170, 116, 446, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "login_label", text: "ชื่อเข้าระบบ", bounds: [24, 171, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "login", text: "ภาษาอังกฤษตัวเล็ก เช่น somchai", bounds: [170, 164, 446, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "password_label", text: "รหัสผ่าน", bounds: [24, 219, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "อย่างน้อย 4 ตัว", bounds: [170, 212, 446, 34], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "again_label", text: "รหัสผ่านอีกครั้ง", bounds: [24, 267, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "again", text: "ให้ตรงกับช่องบน", bounds: [170, 260, 446, 34], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_label", text: "ชื่อเครื่อง", bounds: [24, 315, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "machine", text: "ภาษาอังกฤษ ตัวเลข และ - เช่น office-1", bounds: [170, 308, 446, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "ย้อนกลับ", bounds: [20, 396, 120, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "next", text: "ถัดไป", bounds: [476, 396, 144, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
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
    ("line.Text", "The computer's name is filled in for you; change anything you like"),
    ("login.Text", "Small English letters, e.g. somchai"),
    ("login_label.Text", "User name"),
    ("machine.Text", "English letters, digits and -, e.g. office-1"),
    ("machine_label.Text", "Computer name"),
    ("name.Text", "The name shown; Thai is fine"),
    ("name_label.Text", "Name"),
    ("next.Text", "Next"),
    ("password.Text", "At least 4 characters"),
    ("password_label.Text", "Password"),
    ("step1.Text", "1 Language"),
    ("step2.Text", "2 Network"),
    ("step3.Text", "3 Person"),
    ("step4.Text", "4 Disk"),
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
pub const OWN_CSS: &str = "#step3 { font-weight: bold }\n#title { font-weight: bold }\n";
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
