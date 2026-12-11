// Made by Phai Studio from boot.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Boot",
    title: "เริ่มระบบ",
    size: [1280, 800],
    controls: &[
        Control { kind: Kind::Picture, id: "mark", text: "", bounds: [576, 273, 128, 128], anchor: 16, class: "app", image: "mark", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "bar", text: "", bounds: [480, 441, 320, 14], anchor: 16, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "percent", text: "0%", bounds: [440, 465, 400, 24], anchor: 16, class: "center", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "status", text: "กำลังเริ่มระบบ", bounds: [240, 497, 800, 28], anchor: 16, class: "center", image: "", font_size: 12, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step", text: "", bounds: [240, 525, 800, 20], anchor: 16, class: "dim center", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "failed_1", text: "", bounds: [240, 555, 800, 22], anchor: 16, class: "warning center", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "failed_2", text: "", bounds: [240, 577, 800, 22], anchor: 16, class: "warning center", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "failed_3", text: "", bounds: [240, 599, 800, 22], anchor: 16, class: "warning center", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "trouble", text: "", bounds: [360, 235, 560, 330], anchor: 16, class: "card warning", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "trouble_mark", text: "", bounds: [388, 257, 32, 32], anchor: 16, class: "app", image: "mark", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "trouble_title", text: "เข้าเดสก์ท็อปไม่สำเร็จ", bounds: [434, 252, 460, 40], anchor: 16, class: "warning", image: "", font_size: 15, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "trouble_what", text: "", bounds: [388, 304, 504, 28], anchor: 16, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "key_enter", text: "Enter", bounds: [388, 353, 72, 32], anchor: 16, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "say_enter", text: "ลองเข้าเดสก์ท็อปอีกครั้ง", bounds: [538, 353, 354, 32], anchor: 16, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "key_r", text: "R", bounds: [388, 399, 44, 32], anchor: 16, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "say_r", text: "เริ่มเครื่องใหม่แบบกู้ระบบ (recovery)", bounds: [538, 399, 354, 32], anchor: 16, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "key_console", text: "Ctrl+Alt+F2", bounds: [388, 445, 124, 32], anchor: 16, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "say_console", text: "ดูข้อความของระบบ", bounds: [538, 445, 354, 32], anchor: 16, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "trouble_log", text: "บันทึกการเริ่มระบบ: /var/log/phai-init.log", bounds: [388, 529, 504, 22], anchor: 16, class: "dim", image: "", font_size: 9, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "Starting"),
    ("key_console.Text", "Ctrl+Alt+F2"),
    ("key_enter.Text", "Enter"),
    ("key_r.Text", "R"),
    ("percent.Text", "0%"),
    ("say_console.Text", "See the system's messages"),
    ("say_enter.Text", "Try the desktop again"),
    ("say_r.Text", "Restart in recovery"),
    ("status.Text", "Starting the system"),
    ("trouble_log.Text", "Boot log: /var/log/phai-init.log"),
    ("trouble_title.Text", "The desktop did not start"),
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
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait BootEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: BootEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
