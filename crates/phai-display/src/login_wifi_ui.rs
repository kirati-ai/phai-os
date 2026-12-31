// Made by Phai Studio from login_wifi.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "LoginWifi",
    title: "เลือก Wi-Fi",
    size: [360, 392],
    controls: &[
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [0, 0, 360, 392], anchor: 15, class: "card glass", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "icon", text: "", bounds: [18, 16, 22, 22], anchor: 3, class: "", image: "wifi", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "เลือก Wi-Fi", bounds: [48, 14, 250, 26], anchor: 7, class: "", image: "", font_size: 12, bold: true, on_click: "" },
        Control { kind: Kind::Button, id: "scan", text: "", bounds: [310, 12, 32, 32], anchor: 6, class: "soft", image: "restart", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "nets", text: "ไม่พบเครือข่าย Wi-Fi", bounds: [16, 54, 328, 196], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "pass", text: "รหัสผ่าน Wi-Fi", bounds: [16, 262, 328, 34], anchor: 13, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "", bounds: [16, 304, 328, 24], anchor: 13, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "join", text: "เชื่อมต่อ", bounds: [16, 340, 200, 36], anchor: 13, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "power", text: "เปิด Wi-Fi", bounds: [16, 340, 200, 36], anchor: 13, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "close", text: "ปิด", bounds: [228, 340, 116, 36], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("close.Text", "Close"),
    ("form.Title", "Choose Wi-Fi"),
    ("join.Text", "Connect"),
    ("nets.Text", "No Wi-Fi network found"),
    ("pass.Text", "Wi-Fi password"),
    ("power.Text", "Turn Wi-Fi on"),
    ("title.Text", "Choose Wi-Fi"),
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
pub const OWN_CSS: &str = "#title { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait LoginWifiEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: LoginWifiEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
