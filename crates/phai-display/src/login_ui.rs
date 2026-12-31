// Made by Phai Studio from login.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Login",
    title: "เข้าสู่ระบบ",
    size: [1280, 800],
    controls: &[
        Control { kind: Kind::Picture, id: "logo_large", text: "", bounds: [576, 14, 128, 128], anchor: 16, class: "app", image: "logo", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "logo", text: "", bounds: [596, 46, 88, 88], anchor: 16, class: "app", image: "logo", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "time", text: "14:05:09", bounds: [340, 150, 600, 84], anchor: 16, class: "center clock", image: "", font_size: 56, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "date", text: "วันพุธที่ 9 ธันวาคม พ.ศ. 2569", bounds: [340, 232, 600, 32], anchor: 16, class: "center", image: "", font_size: 17, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "os_kernel", text: "Phai Kernel", bounds: [340, 282, 600, 24], anchor: 16, class: "center", image: "", font_size: 14, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "os_th", text: "ระบบปฏิบัติการไผ่", bounds: [240, 304, 800, 56], anchor: 16, class: "center", image: "", font_size: 36, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "os_ver", text: "Phai Desktop 1.0.0", bounds: [340, 362, 600, 28], anchor: 16, class: "center", image: "", font_size: 15, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [430, 315, 420, 250], anchor: 16, class: "card glass", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "face", text: "", bounds: [628, 341, 24, 24], anchor: 16, class: "", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "who", text: "รุ่ง", bounds: [340, 372, 600, 30], anchor: 16, class: "center", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "asks", text: "ใส่รหัสผ่านเพื่อเข้าใช้", bounds: [340, 405, 600, 24], anchor: 16, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "", bounds: [470, 447, 340, 36], anchor: 16, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "name", text: "", bounds: [470, 447, 340, 36], anchor: 16, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "hint", text: "กด Enter เพื่อเข้าใช้ · ~ สลับไทย/อังกฤษ", bounds: [340, 495, 600, 24], anchor: 16, class: "center muted", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "hint_people", text: "กด Enter เพื่อเข้าใช้ · ลูกศรซ้ายขวาเลือกคน · ~ สลับไทย/อังกฤษ", bounds: [340, 495, 600, 24], anchor: 16, class: "center muted", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "busy", text: "กำลังถามเซิร์ฟเวอร์ของออฟฟิศ...", bounds: [340, 495, 600, 24], anchor: 16, class: "center", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "wrong", text: "รหัสผ่านไม่ถูกต้อง", bounds: [340, 495, 600, 24], anchor: 16, class: "center danger", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "people", text: "", bounds: [20, 587, 1240, 104], anchor: 5, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "power", text: "", bounds: [1226, 744, 36, 36], anchor: 12, class: "soft", image: "power", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "wifi", text: "", bounds: [1182, 744, 36, 36], anchor: 12, class: "soft", image: "wifi", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("asks.Text", "Type your password to log in"),
    ("busy.Text", "Asking the office's Server..."),
    ("date.Text", "Wednesday 9 December 2026"),
    ("form.Title", "Log in"),
    ("hint.Text", "Press Enter to log in · ~ switches Thai/English"),
    ("hint_people.Text", "Press Enter to log in · ← → choose who · ~ switches Thai/English"),
    ("menu.power.restart", "Restart"),
    ("menu.power.shutdown", "Shut down"),
    ("menu.power.sleep", "Sleep"),
    ("os_kernel.Text", "Phai Kernel"),
    ("os_th.Text", "Phai Operating System"),
    ("os_ver.Text", "Phai Desktop 1.0.0"),
    ("time.Text", "14:05"),
    ("who.Text", "Rung"),
    ("wrong.Text", "Wrong password"),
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
pub const OWN_CSS: &str = "#time { font-weight: bold }\n#who { font-weight: bold }\n";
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
pub trait LoginEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: LoginEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
