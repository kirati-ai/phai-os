// Made by Phai Studio from install.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Install",
    title: "ติดตั้งเซิร์ฟเวอร์ไผ่ลงดิสก์",
    size: [440, 760],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ติดตั้งเซิร์ฟเวอร์ไผ่ลงดิสก์", bounds: [16, 12, 408, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [16, 52, 408, 24], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "none", text: "ไม่พบดิสก์ที่ติดตั้งได้", bounds: [16, 82, 408, 24], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_disk", text: "ดิสก์", bounds: [16, 112, 408, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "disk", text: "", bounds: [16, 140, 408, 100], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "erase", text: "ฉันเข้าใจว่าทุกอย่างในดิสก์นี้จะถูกลบ", bounds: [16, 248, 408, 28], anchor: 3, class: "warning", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_machine", text: "เครื่องนี้", bounds: [16, 288, 408, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_hostname", text: "ชื่อเครื่อง (ตัวอักษรอังกฤษ ตัวเลข และ - )", bounds: [16, 316, 408, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "hostname", text: "", bounds: [16, 338, 408, 32], anchor: 3, class: "latin", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_person", text: "ผู้ใช้เครื่องนี้", bounds: [16, 384, 408, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "person_note", text: "โปรแกรมทั้งหมดทำงานในชื่อนี้ ไม่ใช่ผู้ดูแลระบบ (root)", bounds: [16, 410, 408, 20], anchor: 3, class: "muted note", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_full_name", text: "ชื่อ", bounds: [16, 436, 408, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "full_name", text: "", bounds: [16, 458, 408, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_login", text: "ชื่อเข้าระบบ", bounds: [16, 498, 408, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "login", text: "ภาษาอังกฤษตัวเล็ก", bounds: [16, 520, 408, 32], anchor: 3, class: "username", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_password", text: "รหัสผ่าน", bounds: [16, 560, 408, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "อย่างน้อย 4 ตัว", bounds: [16, 582, 408, 32], anchor: 3, class: "password new-password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_again", text: "รหัสผ่านอีกครั้ง", bounds: [16, 622, 408, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "again", text: "ให้ตรงกับช่องบน", bounds: [16, 644, 408, 32], anchor: 3, class: "password new-password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "install", text: "ติดตั้ง", bounds: [16, 690, 180, 40], anchor: 3, class: "primary", image: "install", font_size: 0, bold: false, on_click: "install" },
        Control { kind: Kind::Label, id: "note", text: "ไม่ต้องต่ออินเทอร์เน็ต ใช้เวลาไม่กี่นาที", bounds: [16, 736, 408, 20], anchor: 3, class: "muted note", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &[];

/// The form's words in `lang` (`en`); none when it has none in that language: its own then.
pub fn words(lang: &str) -> Option<phai_surface::words::Table> {
    let _ = lang;
    None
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
pub trait InstallEvents {
    fn install(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: InstallEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "install" => events.install(c),
        _ => {}
    }
}
