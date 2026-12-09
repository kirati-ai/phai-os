// Made by Phai Studio from sql.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Sql",
    title: "Phai SQL",
    size: [720, 648],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ฐานข้อมูลของออฟฟิศ", bounds: [24, 16, 500, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "toggle", text: "เปิดใช้", bounds: [556, 16, 140, 36], anchor: 3, class: "primary", image: "power", font_size: 0, bold: false, on_click: "toggle" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 672, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "office", text: "ให้เครื่องในออฟฟิศเข้าได้ (ผ่าน TLS เท่านั้น)", bounds: [24, 88, 520, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "office" },
        Control { kind: Kind::Label, id: "reach", text: "", bounds: [24, 118, 672, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_dbs", text: "ฐานข้อมูลในเครื่องนี้", bounds: [24, 152, 400, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "dbs", text: "ยังไม่มีฐานข้อมูล โปรแกรมสร้างเองด้วย CREATE DATABASE", bounds: [24, 178, 672, 112], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_users", text: "ผู้ใช้", bounds: [24, 296, 400, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "users", text: "ยังไม่มีผู้ใช้ จึงยังไม่มีใครเข้าได้ ตั้งผู้ใช้แรกข้างล่าง", bounds: [24, 322, 672, 112], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 444, 672, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_user", text: "ชื่อผู้ใช้", bounds: [24, 460, 110, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "user", text: "เช่น erp", bounds: [140, 454, 200, 38], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_from", text: "เข้าจาก", bounds: [356, 460, 80, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "from", text: "", bounds: [440, 454, 256, 38], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_role", text: "บทบาท", bounds: [24, 506, 110, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "role", text: "", bounds: [140, 500, 556, 38], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_pass", text: "รหัสผ่าน", bounds: [24, 552, 110, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "pass", text: "อย่างน้อย 8 ตัว", bounds: [140, 546, 250, 38], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_again", text: "อีกครั้ง", bounds: [406, 552, 80, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "again", text: "", bounds: [490, 546, 206, 38], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 602, 350, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "new", text: "ผู้ใช้ใหม่", bounds: [388, 596, 150, 40], anchor: 9, class: "", image: "add", font_size: 0, bold: false, on_click: "new_user" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [546, 596, 150, 40], anchor: 9, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "save" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("dbs.Text", "No database yet: programs make their own with CREATE DATABASE"),
    ("form.Title", "Phai SQL"),
    ("l_again.Text", "Again"),
    ("l_dbs.Text", "Databases on this machine"),
    ("l_from.Text", "From"),
    ("l_pass.Text", "Password"),
    ("l_role.Text", "Role"),
    ("l_user.Text", "User name"),
    ("l_users.Text", "Users"),
    ("new.Text", "New user"),
    ("office.Text", "Let the office's machines in (over TLS only)"),
    ("pass.Text", "At least 8 characters"),
    ("save.Text", "Save"),
    ("state.Text", "Reading…"),
    ("title.Text", "The office's databases"),
    ("toggle.Text", "Turn on"),
    ("user.Text", "e.g. erp"),
    ("users.Text", "No user yet, so nobody can log in: set the first one below"),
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
pub const OWN_CSS: &str = "#l_dbs { font-weight: bold }\n#l_users { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SqlEvents {
    fn toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn office(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn new_user(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn save(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SqlEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "toggle" => events.toggle(c),
        "office" => events.office(c),
        "new_user" => events.new_user(c),
        "save" => events.save(c),
        _ => {}
    }
}
