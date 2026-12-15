// Made by Phai Studio from secure.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Secure",
    title: "ความปลอดภัย",
    size: [1280, 800],
    controls: &[
        Control { kind: Kind::Panel, id: "shade", text: "", bounds: [0, 0, 1280, 800], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "who", text: "ไผ่ทดสอบ", bounds: [440, 172, 400, 36], anchor: 16, class: "center", image: "", font_size: 22, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "hint", text: "เลือกสิ่งที่ต้องการทำ", bounds: [440, 210, 400, 24], anchor: 16, class: "center dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lock", text: "", bounds: [490, 252, 300, 46], anchor: 16, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lock", text: "", bounds: [508, 263, 24, 24], anchor: 16, class: "tile tile-orange", image: "lock", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_lock", text: "ล็อก", bounds: [546, 261, 228, 28], anchor: 16, class: "", image: "", font_size: 12, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "switch", text: "", bounds: [490, 304, 300, 46], anchor: 16, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_switch", text: "", bounds: [508, 315, 24, 24], anchor: 16, class: "tile tile-blue", image: "people", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_switch", text: "สลับผู้ใช้", bounds: [546, 313, 228, 28], anchor: 16, class: "", image: "", font_size: 12, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "logout", text: "", bounds: [490, 356, 300, 46], anchor: 16, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_logout", text: "", bounds: [508, 367, 24, 24], anchor: 16, class: "tile tile-gray", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_logout", text: "ออกจากระบบ", bounds: [546, 365, 228, 28], anchor: 16, class: "", image: "", font_size: 12, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "password", text: "", bounds: [490, 408, 300, 46], anchor: 16, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_password", text: "", bounds: [508, 419, 24, 24], anchor: 16, class: "tile tile-green", image: "key", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_password", text: "เปลี่ยนรหัสผ่าน", bounds: [546, 417, 228, 28], anchor: 16, class: "", image: "", font_size: 12, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "tasks", text: "", bounds: [490, 460, 300, 46], anchor: 16, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_tasks", text: "", bounds: [508, 471, 24, 24], anchor: 16, class: "tile tile-red", image: "close", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_tasks", text: "บังคับปิดโปรแกรม", bounds: [546, 469, 228, 28], anchor: 16, class: "", image: "", font_size: 12, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิก", bounds: [580, 532, 120, 36], anchor: 16, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "power", text: "", bounds: [1226, 744, 36, 36], anchor: 12, class: "soft", image: "power", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("cancel.Text", "Cancel"),
    ("form.Title", "Security"),
    ("hint.Text", "Choose what to do"),
    ("l_lock.Text", "Lock"),
    ("l_logout.Text", "Sign out"),
    ("l_password.Text", "Change a password"),
    ("l_switch.Text", "Switch user"),
    ("l_tasks.Text", "Force close programs"),
    ("menu.power.restart", "Restart"),
    ("menu.power.shutdown", "Shut down"),
    ("menu.power.sleep", "Sleep"),
    ("who.Text", "Phai Tester"),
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
pub const OWN_CSS: &str = "#who { font-weight: bold }\n";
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
        "power" => Some(menu_power_in(table)),
        _ => None,
    }
}

/// The menu "power" as designed.
pub fn menu_power() -> Vec<phai_surface::MenuItem> {
    menu_power_in(None)
}

/// The menu "power", in English when `english`.
pub fn menu_power_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_power_in(if english { words("en") } else { None })
}

/// The menu "power" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_power_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("sleep", word(table, "menu.power.sleep", "พักเครื่อง")).icon("night").keys("").class("tile tile-indigo"),
        MenuItem::new("restart", word(table, "menu.power.restart", "เริ่มใหม่")).icon("restart").keys("").class("tile tile-blue"),
        MenuItem::new("shutdown", word(table, "menu.power.shutdown", "ปิดเครื่อง")).icon("power").keys("").class("tile tile-red"),
    ]
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SecureEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SecureEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
