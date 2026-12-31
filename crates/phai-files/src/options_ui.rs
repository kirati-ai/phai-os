// Made by Phai Studio from options.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Options",
    title: "ตัวเลือก",
    size: [460, 440],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ตัวเลือกของไฟล์", bounds: [22, 16, 416, 32], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "s_open", text: "การเปิด", bounds: [22, 58, 416, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "single_click", text: "คลิกครั้งเดียวเพื่อเปิด (เหมือนลิงก์)", bounds: [22, 82, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "pane", text: "เปิดบานรายละเอียดเมื่อเปิดหน้าต่าง", bounds: [22, 112, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "s_show", text: "การแสดง", bounds: [22, 150, 416, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "icons_only", text: "แสดงไอคอนเสมอ ไม่แสดงรูปย่อ", bounds: [22, 174, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "hidden", text: "แสดงไฟล์และโฟลเดอร์ที่ซ่อนอยู่", bounds: [22, 204, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "full_path", text: "แสดงที่อยู่เต็มในแถบชื่อเรื่อง", bounds: [22, 234, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "s_delete", text: "การลบ", bounds: [22, 272, 416, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "ask_trash", text: "ถามก่อนย้ายไปถังขยะ", bounds: [22, 296, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "restore", text: "คืนค่าเริ่มต้น", bounds: [22, 342, 150, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "restore" },
        Control { kind: Kind::Button, id: "ok", text: "ตกลง", bounds: [126, 394, 100, 32], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "ok" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิก", bounds: [232, 394, 100, 32], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "cancel" },
        Control { kind: Kind::Button, id: "apply", text: "นำไปใช้", bounds: [338, 394, 100, 32], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "apply" },
    ],
};

/// A window of one size (the form's `border` is a fixed one): the program's `one_size()` gives it.
pub const ONE_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("apply.Text", "Apply"),
    ("ask_trash.Text", "Ask before moving to the Trash"),
    ("cancel.Text", "Cancel"),
    ("form.Title", "Options"),
    ("full_path.Text", "Show the full path in the title bar"),
    ("hidden.Text", "Show hidden files and folders"),
    ("icons_only.Text", "Always show icons, never thumbnails"),
    ("ok.Text", "OK"),
    ("pane.Text", "Show the details pane when a window opens"),
    ("restore.Text", "Restore defaults"),
    ("s_delete.Text", "Deleting"),
    ("s_open.Text", "Opening"),
    ("s_show.Text", "Showing"),
    ("single_click.Text", "Single-click to open (like a link)"),
    ("title.Text", "File options"),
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
pub trait OptionsEvents {
    fn restore(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ok(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn apply(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: OptionsEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "restore" => events.restore(c),
        "ok" => events.ok(c),
        "cancel" => events.cancel(c),
        "apply" => events.apply(c),
        _ => {}
    }
}
