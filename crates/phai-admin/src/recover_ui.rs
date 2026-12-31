// Made by Phai Studio from recover.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Recover",
    title: "ตั้งรหัสผ่านใหม่",
    size: [420, 536],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ตั้งรหัสผ่านใหม่", bounds: [16, 12, 388, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "done", text: "", bounds: [16, 52, 388, 24], anchor: 3, class: "success start-hidden", image: "yes", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [16, 52, 388, 24], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "first", text: "เครื่องนี้ยังไม่มีผู้ดูแล สร้างผู้ดูแลออฟฟิศคนแรก แล้วเข้าสู่ระบบด้วยชื่อนี้", bounds: [16, 82, 388, 40], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_display", text: "ชื่อ", bounds: [16, 128, 388, 20], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "display", text: "", bounds: [16, 150, 388, 32], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_login", text: "ชื่อเข้าระบบ", bounds: [16, 188, 388, 20], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "login", text: "ภาษาอังกฤษตัวเล็ก", bounds: [16, 210, 388, 32], anchor: 3, class: "username start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_admins", text: "ผู้ดูแล", bounds: [16, 128, 388, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "admins", text: "", bounds: [16, 150, 388, 92], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_password", text: "รหัสผ่านใหม่", bounds: [16, 250, 388, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "อย่างน้อย 8 ตัว", bounds: [16, 272, 388, 32], anchor: 3, class: "password new-password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_again", text: "รหัสผ่านใหม่อีกครั้ง", bounds: [16, 312, 388, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "again", text: "ให้ตรงกับช่องบน", bounds: [16, 334, 388, 32], anchor: 3, class: "password new-password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_spare", text: "รหัสกู้คืนหนึ่งชุด หรือเลข 6 หลักจากมือถือ", bounds: [16, 374, 388, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "spare", text: "เช่น K7QM-4XNP", bounds: [16, 396, 388, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "reset", text: "ตั้งรหัสผ่านใหม่", bounds: [16, 444, 180, 40], anchor: 3, class: "primary", image: "key", font_size: 0, bold: false, on_click: "reset" },
        Control { kind: Kind::Button, id: "make_first", text: "สร้างผู้ดูแล", bounds: [208, 444, 196, 40], anchor: 3, class: "primary start-hidden", image: "user", font_size: 0, bold: false, on_click: "make_first" },
        Control { kind: Kind::Label, id: "note", text: "ทำได้เฉพาะคนที่เห็นจอของเครื่อง ตั้งแล้วเข้าสู่ระบบด้วยรหัสผ่านใหม่", bounds: [16, 494, 388, 36], anchor: 3, class: "muted note", image: "", font_size: 0, bold: false, on_click: "" },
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
pub trait RecoverEvents {
    fn reset(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn make_first(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: RecoverEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "reset" => events.reset(c),
        "make_first" => events.make_first(c),
        _ => {}
    }
}
