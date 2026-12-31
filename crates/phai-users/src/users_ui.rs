// Made by Phai Studio from users.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Users",
    title: "ผู้ใช้ไผ่ · Phai Users",
    size: [640, 540],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "คนที่ใช้เครื่องนี้", bounds: [24, 16, 592, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "list", text: "ยังไม่มีผู้ใช้", bounds: [24, 58, 592, 118], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "sql_ssh", text: "เข้าฐานข้อมูลผ่าน SSH ได้", bounds: [24, 184, 592, 28], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "sql_ssh" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 218, 592, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "addtitle", text: "เพิ่มผู้ใช้", bounds: [24, 232, 592, 36], anchor: 13, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_full", text: "ชื่อที่แสดง", bounds: [24, 284, 200, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "full", text: "ภาษาไทยได้ เช่น น้อย สมใจ", bounds: [230, 278, 386, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_login", text: "ชื่อเข้าใช้", bounds: [24, 330, 200, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "login", text: "อังกฤษตัวเล็ก ตัวเลข เช่น noi", bounds: [230, 324, 386, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_pw", text: "รหัสผ่าน", bounds: [24, 376, 200, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "pw", text: "", bounds: [230, 370, 386, 38], anchor: 9, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_pw2", text: "พิมพ์รหัสผ่านอีกครั้ง", bounds: [24, 422, 200, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "pw2", text: "", bounds: [230, 416, 386, 38], anchor: 9, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 488, 420, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add", text: "เพิ่มผู้ใช้", bounds: [466, 482, 150, 40], anchor: 12, class: "primary", image: "add", font_size: 0, bold: false, on_click: "add" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("add.Text", "Add user"),
    ("addtitle.Text", "Add a user"),
    ("form.Title", "Phai Users"),
    ("full.Text", "Any language, e.g. Noi Somjai"),
    ("l_full.Text", "Display name"),
    ("l_login.Text", "Login name"),
    ("l_pw.Text", "Password"),
    ("l_pw2.Text", "Type the password again"),
    ("list.Text", "No users yet"),
    ("login.Text", "Small letters and digits, e.g. noi"),
    ("sql_ssh.Text", "Can reach the database through SSH"),
    ("title.Text", "People who use this computer"),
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
pub trait UsersEvents {
    fn sql_ssh(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: UsersEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "sql_ssh" => events.sql_ssh(c),
        "add" => events.add(c),
        _ => {}
    }
}
