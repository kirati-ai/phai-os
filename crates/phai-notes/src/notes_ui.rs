// Made by Phai Studio from notes.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Notes",
    title: "สมุดจด",
    size: [640, 480],
    controls: &[
        Control { kind: Kind::Panel, id: "menubar", text: "file | ไฟล์\nedit | แก้ไข\nview | มุมมอง\n", bounds: [0, 0, 640, 32], anchor: 7, class: "menubar", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Text, id: "page", text: "พิมพ์ที่นี่ บันทึกให้เองทุกครั้งที่หยุดพิมพ์", bounds: [8, 38, 624, 408], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "status", text: "", bounds: [14, 452, 612, 24], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The controls' words in English, by id: `live.english = Some(ENGLISH)` shows the form in English.
pub static ENGLISH: &[(&str, &str)] = &[
];

/// The form's theme as designed (its `theme`, the project's sheet): laid over Phai OS's own look.
pub const THEME_CSS: &str = "";
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// A menu by its name (`file` for `menu_file`), for a menu bar's titles (a panel of class `menubar`).
pub fn menu_named(name: &str, english: bool) -> Option<Vec<phai_surface::MenuItem>> {
    let _ = english;
    match name {
        "file" => Some(menu_file_for(english)),
        "edit" => Some(menu_edit_for(english)),
        "view" => Some(menu_view_for(english)),
        _ => None,
    }
}

/// The menu "file" as designed.
pub fn menu_file() -> Vec<phai_surface::MenuItem> {
    menu_file_for(false)
}

/// The menu "file", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_file_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("new_page", "หน้าใหม่").icon("add").keys("Ctrl+N"),
        MenuItem::new("new_window", "หน้าต่างใหม่").icon("window").keys("Ctrl+Shift+N"),
        MenuItem::line(),
        MenuItem::new("save", "บันทึก").icon("ok").keys("Ctrl+S"),
        MenuItem::new("admin", "เปิดในฐานะผู้ดูแลเครื่อง").icon("key").keys(""),
        MenuItem::line(),
        MenuItem::new("close", "ปิดหน้าต่าง").icon("").keys("Ctrl+W"),
    ]
}

/// The menu "edit" as designed.
pub fn menu_edit() -> Vec<phai_surface::MenuItem> {
    menu_edit_for(false)
}

/// The menu "edit", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_edit_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("select_all", "เลือกทั้งหมด").icon("").keys("Ctrl+A"),
        MenuItem::new("date_time", "วันที่และเวลา").icon("clock").keys("F5"),
    ]
}

/// The menu "view" as designed.
pub fn menu_view() -> Vec<phai_surface::MenuItem> {
    menu_view_for(false)
}

/// The menu "view", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_view_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("status_bar", "แถบสถานะ").icon("").keys(""),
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
