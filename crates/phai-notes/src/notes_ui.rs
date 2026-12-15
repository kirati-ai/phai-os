// Made by Phai Studio from notes.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Notes",
    title: "สมุดจดไผ่ · Phai Notes",
    size: [640, 480],
    controls: &[
        Control { kind: Kind::Panel, id: "menubar", text: "file | ไฟล์\nedit | แก้ไข\nview | มุมมอง\n", bounds: [0, 0, 640, 32], anchor: 7, class: "menubar", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Text, id: "page", text: "พิมพ์ที่นี่ บันทึกให้เองทุกครั้งที่หยุดพิมพ์", bounds: [8, 38, 624, 408], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "status", text: "", bounds: [14, 452, 612, 24], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "Phai Notes"),
    ("menu.edit.date_time", "Date and time"),
    ("menu.edit.select_all", "Select all"),
    ("menu.file.admin", "Open as the machine's administrator"),
    ("menu.file.close", "Close window"),
    ("menu.file.new_page", "New page"),
    ("menu.file.new_window", "New window"),
    ("menu.file.save", "Save"),
    ("menu.view.status_bar", "Status bar"),
    ("menubar.Text", "file | File\nedit | Edit\nview | View\n"),
    ("page.Text", "Type here. It saves itself whenever you stop typing."),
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

/// A menu by its name (`file` for `menu_file`), for a menu bar's titles (a panel of class `menubar`),
/// in English when `english` (`live.english()`).
pub fn menu_named(name: &str, english: bool) -> Option<Vec<phai_surface::MenuItem>> {
    menu_named_in(name, if english { words("en") } else { None })
}

/// A menu by its name in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_named_in(name: &str, table: Option<phai_surface::words::Table>) -> Option<Vec<phai_surface::MenuItem>> {
    let _ = table;
    match name {
        "file" => Some(menu_file_in(table)),
        "edit" => Some(menu_edit_in(table)),
        "view" => Some(menu_view_in(table)),
        _ => None,
    }
}

/// The menu "file" as designed.
pub fn menu_file() -> Vec<phai_surface::MenuItem> {
    menu_file_in(None)
}

/// The menu "file", in English when `english`.
pub fn menu_file_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_file_in(if english { words("en") } else { None })
}

/// The menu "file" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_file_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("new_page", word(table, "menu.file.new_page", "หน้าใหม่")).icon("add").keys("Ctrl+N"),
        MenuItem::new("new_window", word(table, "menu.file.new_window", "หน้าต่างใหม่")).icon("window").keys("Ctrl+Shift+N"),
        MenuItem::line(),
        MenuItem::new("save", word(table, "menu.file.save", "บันทึก")).icon("ok").keys("Ctrl+S"),
        MenuItem::new("admin", word(table, "menu.file.admin", "เปิดในฐานะผู้ดูแลเครื่อง")).icon("shield").keys(""),
        MenuItem::line(),
        MenuItem::new("close", word(table, "menu.file.close", "ปิดหน้าต่าง")).icon("").keys("Ctrl+W"),
    ]
}

/// The menu "edit" as designed.
pub fn menu_edit() -> Vec<phai_surface::MenuItem> {
    menu_edit_in(None)
}

/// The menu "edit", in English when `english`.
pub fn menu_edit_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_edit_in(if english { words("en") } else { None })
}

/// The menu "edit" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_edit_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("select_all", word(table, "menu.edit.select_all", "เลือกทั้งหมด")).icon("").keys("Ctrl+A"),
        MenuItem::new("date_time", word(table, "menu.edit.date_time", "วันที่และเวลา")).icon("clock").keys("F5"),
    ]
}

/// The menu "view" as designed.
pub fn menu_view() -> Vec<phai_surface::MenuItem> {
    menu_view_in(None)
}

/// The menu "view", in English when `english`.
pub fn menu_view_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_view_in(if english { words("en") } else { None })
}

/// The menu "view" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_view_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("status_bar", word(table, "menu.view.status_bar", "แถบสถานะ")).icon("").keys(""),
    ]
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait NotesEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: NotesEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
